//! Generic CSV / JSON import with a user-chosen column mapping.
//!
//! The UI first asks for a [`preview`] (column names plus a few rows), lets the user map columns
//! to fields, then calls [`import_file`]. Imported rows are tagged with a tool name chosen by the
//! user (`custom:<slug>` source id) and deduplicated by a hash of the whole row, so importing the
//! same file twice changes nothing.

use std::path::Path;
use ts_rs::TS;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{ParseOutput, Tokens, UsageEvent};
use crate::sources::{infer_provider, short_hash};
use crate::util::{epoch_to_ms, parse_ts};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum FileKind {
    Csv,
    Json,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Preview {
    pub kind: FileKind,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Best guess for each field, by column name.
    pub suggested: Mapping,
}

/// Which column feeds which field. `None` = not present.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct Mapping {
    pub date: Option<String>,
    pub model: Option<String>,
    pub input: Option<String>,
    pub output: Option<String>,
    pub reasoning: Option<String>,
    pub cache_read: Option<String>,
    pub cache_write: Option<String>,
    pub cost: Option<String>,
    pub session: Option<String>,
    pub project: Option<String>,
    /// Input column already includes cache read/write (subtract them).
    pub input_includes_cache: bool,
    /// Tool name shown in the app, e.g. "Windsurf".
    pub tool_name: String,
}

/// Source id for imported rows: `custom:<slug of tool name>`.
pub fn source_id_for(tool_name: &str) -> String {
    let slug: String = tool_name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    format!(
        "custom:{}",
        if slug.is_empty() {
            "import".into()
        } else {
            slug
        }
    )
}

fn kind_of(path: &Path) -> FileKind {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("json") | Some("jsonl") | Some("ndjson") => FileKind::Json,
        _ => FileKind::Csv,
    }
}

/// Rows as (column → string value), in file order.
fn read_rows(
    path: &Path,
    limit: Option<usize>,
) -> Result<(FileKind, Vec<String>, Vec<Vec<String>>)> {
    let kind = kind_of(path);
    match kind {
        FileKind::Csv => {
            let mut rdr = csv::ReaderBuilder::new()
                .flexible(true)
                .trim(csv::Trim::All)
                .from_path(path)
                .with_context(|| format!("cannot open {}", path.display()))?;
            let cols: Vec<String> = rdr
                .headers()?
                .iter()
                .map(|s| s.trim_start_matches('\u{feff}').to_string())
                .collect();
            let mut rows = Vec::new();
            for rec in rdr.records() {
                if limit.is_some_and(|l| rows.len() >= l) {
                    break;
                }
                let rec = rec?;
                rows.push(rec.iter().map(str::to_string).collect());
            }
            Ok((kind, cols, rows))
        }
        FileKind::Json => {
            let text = std::fs::read_to_string(path)?;
            let items: Vec<Value> = match serde_json::from_str::<Value>(&text) {
                Ok(Value::Array(a)) => a,
                Ok(Value::Object(o)) => {
                    // `{ "data": [...] }`-style wrappers: take the first array of objects.
                    match o
                        .values()
                        .find(|v| v.as_array().is_some_and(|a| a.iter().all(Value::is_object)))
                    {
                        Some(Value::Array(a)) => a.clone(),
                        _ => vec![Value::Object(o)],
                    }
                }
                Ok(_) => bail!("JSON must be an array of objects"),
                // JSON lines.
                Err(_) => text
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .filter_map(|l| serde_json::from_str(l).ok())
                    .collect(),
            };
            let mut cols: Vec<String> = Vec::new();
            for it in &items {
                flatten_keys(it, "", &mut cols);
            }
            let mut rows = Vec::new();
            for it in items.iter().take(limit.unwrap_or(usize::MAX)) {
                rows.push(cols.iter().map(|c| scalar(lookup(it, c))).collect());
            }
            Ok((kind, cols, rows))
        }
    }
}

fn flatten_keys(v: &Value, prefix: &str, out: &mut Vec<String>) {
    if let Value::Object(m) = v {
        for (k, x) in m {
            let key = if prefix.is_empty() {
                k.clone()
            } else {
                format!("{prefix}.{k}")
            };
            if x.is_object() {
                flatten_keys(x, &key, out);
            } else if !out.contains(&key) {
                out.push(key);
            }
        }
    }
}

fn lookup<'a>(v: &'a Value, dotted: &str) -> Option<&'a Value> {
    dotted.split('.').try_fold(v, |acc, k| acc.get(k))
}

fn scalar(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(x) => x.to_string(),
    }
}

fn guess(cols: &[String], words: &[&str]) -> Option<String> {
    let norm = |s: &str| s.to_lowercase().replace(['_', '-', ' ', '.'], "");
    for w in words {
        if let Some(c) = cols.iter().find(|c| norm(c) == norm(w)) {
            return Some(c.clone());
        }
    }
    for w in words {
        if let Some(c) = cols.iter().find(|c| norm(c).contains(&norm(w))) {
            return Some(c.clone());
        }
    }
    None
}

pub fn suggest(cols: &[String]) -> Mapping {
    Mapping {
        date: guess(
            cols,
            &["timestamp", "date", "time", "created_at", "createdAt"],
        ),
        model: guess(cols, &["model", "model_id", "modelName"]),
        input: guess(
            cols,
            &["input_tokens", "inputTokens", "prompt_tokens", "input"],
        ),
        output: guess(
            cols,
            &[
                "output_tokens",
                "outputTokens",
                "completion_tokens",
                "output",
            ],
        ),
        reasoning: guess(cols, &["reasoning_tokens", "reasoning", "thinking"]),
        cache_read: guess(
            cols,
            &[
                "cache_read_tokens",
                "cache_read",
                "cached_tokens",
                "cacheRead",
            ],
        ),
        cache_write: guess(
            cols,
            &[
                "cache_write_tokens",
                "cache_creation_tokens",
                "cache_write",
                "cacheWrite",
            ],
        ),
        cost: guess(cols, &["cost_usd", "cost", "price", "amount"]),
        session: guess(
            cols,
            &["session_id", "sessionId", "conversation_id", "session"],
        ),
        project: guess(cols, &["project", "cwd", "workspace", "repo"]),
        input_includes_cache: false,
        tool_name: String::new(),
    }
}

pub fn preview(path: &Path) -> Result<Preview> {
    let (kind, columns, rows) = read_rows(path, Some(8))?;
    let suggested = suggest(&columns);
    Ok(Preview {
        kind,
        columns,
        rows,
        suggested,
    })
}

fn parse_date(s: &str) -> Option<i64> {
    let t = s.trim();
    parse_ts(t)
        .or_else(|| t.parse::<f64>().ok().and_then(epoch_to_ms))
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d")
                .ok()
                .and_then(|d| d.and_hms_opt(12, 0, 0))
                .map(|d| d.and_utc().timestamp_millis())
        })
        .or_else(|| {
            [
                "%Y-%m-%d %H:%M:%S",
                "%Y/%m/%d %H:%M:%S",
                "%d.%m.%Y %H:%M",
                "%m/%d/%Y %H:%M",
            ]
            .iter()
            .find_map(|f| chrono::NaiveDateTime::parse_from_str(t, f).ok())
            .map(|d| d.and_utc().timestamp_millis())
        })
}

fn number(s: &str) -> i64 {
    let t = s.trim().replace([',', ' ', '_'], "");
    t.parse::<f64>().map(|f| f as i64).unwrap_or(0).max(0)
}

/// Import a whole file with `mapping`. Rows without a date are skipped and counted.
pub fn import_file(path: &Path, mapping: &Mapping) -> Result<ParseOutput> {
    if mapping.date.is_none() {
        bail!("a date column is required");
    }
    let (_, cols, rows) = read_rows(path, None)?;
    let idx = |c: &Option<String>| c.as_ref().and_then(|c| cols.iter().position(|x| x == c));
    let (di, mi, ii, oi, ri, cri, cwi, ci, si, pi) = (
        idx(&mapping.date),
        idx(&mapping.model),
        idx(&mapping.input),
        idx(&mapping.output),
        idx(&mapping.reasoning),
        idx(&mapping.cache_read),
        idx(&mapping.cache_write),
        idx(&mapping.cost),
        idx(&mapping.session),
        idx(&mapping.project),
    );
    let source = source_id_for(&mapping.tool_name);
    let mut out = ParseOutput {
        full_reparse: true,
        ..Default::default()
    };
    let get = |row: &Vec<String>, i: Option<usize>| -> String {
        i.and_then(|i| row.get(i)).cloned().unwrap_or_default()
    };
    for row in &rows {
        let Some(ts) = parse_date(&get(row, di)) else {
            out.skipped.malformed += 1;
            continue;
        };
        let (cr, cw) = (number(&get(row, cri)), number(&get(row, cwi)));
        let mut input = number(&get(row, ii));
        if mapping.input_includes_cache {
            input = (input - cr - cw).max(0);
        }
        let tokens = Tokens {
            input,
            output: number(&get(row, oi)),
            reasoning: number(&get(row, ri)),
            cache_read: cr,
            cache_write_5m: cw,
            cache_write_1h: 0,
        };
        let cost = ci.and_then(|_| {
            let c = get(row, ci);
            c.trim()
                .trim_start_matches('$')
                .replace(',', "")
                .parse::<f64>()
                .ok()
                .filter(|c| c.is_finite() && *c >= 0.0)
        });
        if tokens.is_zero() && cost.is_none() {
            out.skipped.zero_tokens += 1;
            continue;
        }
        let model = Some(get(row, mi))
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| "unknown".into());
        let fields: Vec<&str> = row.iter().map(String::as_str).collect();
        let mut e = UsageEvent::new(
            &source,
            format!("{source}:{}", short_hash(&fields)),
            model.trim(),
            ts,
        );
        e.tokens = tokens;
        e.cost_reported = cost;
        e.provider = infer_provider(&model);
        e.session_id = Some(get(row, si)).filter(|s| !s.trim().is_empty());
        e.project_path = Some(get(row, pi)).and_then(|p| crate::sources::normalize_project(&p));
        out.events.push(e);
    }
    let (events, dups) = crate::merge::dedup_in_place(std::mem::take(&mut out.events));
    out.events = events;
    out.skipped.duplicate += dups;
    Ok(out)
}

/// Summary of one import, also written to `import_log`.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ImportReport {
    pub source: String,
    pub rows: u64,
    pub inserted: u64,
    pub skipped: u64,
}

/// Parse `path` with `mapping` and store the rows. Re-importing the same file inserts nothing new.
pub fn import_into_db(
    db: &mut crate::db::Db,
    path: &Path,
    mapping: &Mapping,
    bucketer: &crate::tz::Bucketer,
    prices: &crate::pricing::PriceBook,
) -> Result<ImportReport> {
    let out = import_file(path, mapping)?;
    let source = source_id_for(&mapping.tool_name);
    let before = db.event_count()?;
    let tx = db.transaction()?;
    let ctx = crate::db::RowCtx {
        bucketer,
        prices,
        machine: "local",
        file_id: None,
    };
    let dirty = crate::db::Db::upsert_events(&tx, &out.events, &ctx)?;
    crate::db::Db::rebuild_sessions(&tx, &dirty.sessions)?;
    crate::db::Db::rebuild_rollups(&tx, &dirty.days)?;
    let file_name = path
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    tx.execute(
        "INSERT INTO import_log(kind, file_name, imported_at, rows, skipped, message) VALUES(?1,?2,?3,?4,?5,?6)",
        rusqlite::params![
            "generic",
            file_name,
            chrono::Utc::now().timestamp_millis(),
            out.events.len() as i64,
            out.skipped.total() as i64,
            source
        ],
    )?;
    tx.commit()?;
    let after = db.event_count()?;
    Ok(ImportReport {
        source,
        rows: out.events.len() as u64,
        inserted: (after - before).max(0) as u64,
        skipped: out.skipped.total(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_preview_suggests_and_imports() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("usage.csv");
        std::fs::write(
            &p,
            "timestamp,model,prompt_tokens,completion_tokens,cached_tokens,cost_usd,session_id\n\
             2025-01-10T09:00:00Z,gpt-4.1,1000,200,600,$0.0123,s1\n\
             2025-01-10T09:00:00Z,gpt-4.1,1000,200,600,$0.0123,s1\n\
             not-a-date,gpt-4.1,1,1,0,0,s1\n\
             2025-01-11,gpt-4.1-mini,10,5,0,,s2\n",
        )
        .unwrap();
        let pv = preview(&p).unwrap();
        assert_eq!(pv.kind, FileKind::Csv);
        assert_eq!(pv.suggested.input.as_deref(), Some("prompt_tokens"));
        assert_eq!(pv.suggested.cache_read.as_deref(), Some("cached_tokens"));
        let mut m = pv.suggested.clone();
        m.tool_name = "Windsurf (work)".into();
        m.input_includes_cache = true;
        let out = import_file(&p, &m).unwrap();
        assert_eq!(out.events.len(), 2);
        assert_eq!(out.skipped.duplicate, 1);
        assert_eq!(out.skipped.malformed, 1);
        let e = &out.events[0];
        assert_eq!(e.source, "custom:windsurf-work");
        assert_eq!(e.tokens.input, 400);
        assert_eq!(e.cost_reported, Some(0.0123));
        // Same file again → same keys.
        let again = import_file(&p, &m).unwrap();
        assert_eq!(again.events[0].dedup_key, e.dedup_key);
    }

    #[test]
    fn json_nested_keys() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("usage.json");
        std::fs::write(
            &p,
            r#"{"data":[{"createdAt":1736499600,"model":"claude-sonnet-4-5","usage":{"inputTokens":10,"outputTokens":5}}]}"#,
        )
        .unwrap();
        let pv = preview(&p).unwrap();
        assert!(pv.columns.contains(&"usage.inputTokens".to_string()));
        let mut m = pv.suggested.clone();
        m.tool_name = "Other".into();
        let out = import_file(&p, &m).unwrap();
        assert_eq!(out.events.len(), 1);
        assert_eq!(out.events[0].ts, 1_736_499_600_000);
        assert_eq!(out.events[0].tokens.output, 5);
    }

    #[test]
    fn import_into_db_is_idempotent() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("u.csv");
        std::fs::write(
            &p,
            "date,model,input,output\n2025-01-10,gpt-4.1,100,10\n2025-01-11,gpt-4.1,50,5\n",
        )
        .unwrap();
        let mut db = crate::db::Db::open_in_memory().unwrap();
        let b = crate::tz::Bucketer::from_name("UTC");
        let prices = crate::pricing::PriceBook::empty();
        let mut m = suggest(&[
            "date".into(),
            "model".into(),
            "input".into(),
            "output".into(),
        ]);
        m.tool_name = "Windsurf".into();
        let r1 = import_into_db(&mut db, &p, &m, &b, &prices).unwrap();
        assert_eq!((r1.rows, r1.inserted), (2, 2));
        let r2 = import_into_db(&mut db, &p, &m, &b, &prices).unwrap();
        assert_eq!(r2.inserted, 0);
    }
}
