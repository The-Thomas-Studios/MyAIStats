//! Cursor: the usage CSV exported from cursor.com (manual import or "watch my Downloads folder"),
//! and the parsing half of the opt-in "Sync Cursor usage" feature.
//!
// Ported from Tokscale crates/tokscale-core/src/sessions/cursor.rs and
// crates/tokscale-cli/src/cursor.rs (MIT): CSV layouts and column semantics, the dashboard
// usage-event JSON, the `state.vscdb` token location and the session-cookie format.

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
#[cfg(feature = "cursor-sync")]
use serde_json::Value;

use super::{infer_provider, parse_whole, short_hash, Source};
use crate::env::Env;
#[cfg(feature = "cursor-sync")]
use crate::env::Os;
use crate::model::{FileCursor, ParseOutput, SourceId, Tokens, UsageEvent};
use crate::util::parse_ts;
#[cfg(feature = "cursor-sync")]
use crate::util::{json_f64, json_i64, json_str};

pub const ID: SourceId = "cursor";

/// The "watch my Downloads folder" mode. Off by default (enabled from the Sources screen).
pub struct CursorCsv;

impl Source for CursorCsv {
    fn id(&self) -> SourceId {
        ID
    }
    fn display_name(&self) -> &'static str {
        "Cursor"
    }
    fn is_import_only(&self) -> bool {
        true
    }
    fn subscription_billed(&self) -> bool {
        true
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        vec![env.home.join("Downloads")]
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["*.csv".into()]
    }
    fn max_depth(&self) -> usize {
        1
    }
    fn accept_file(&self, path: &Path) -> bool {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("csv"))
            && looks_like_cursor_csv(path)
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        parse_whole(path, prev, |out| {
            let f = std::fs::File::open(path)?;
            parse_csv(f, out)
        })
    }
}

/// Cheap header sniff so unrelated CSVs in Downloads are ignored.
pub fn looks_like_cursor_csv(path: &Path) -> bool {
    let mut head = [0u8; 512];
    let n = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    let s = String::from_utf8_lossy(&head[..n]);
    let first = s.lines().next().unwrap_or("");
    first.contains("Date") && first.contains("Model") && first.contains("Cache Read")
}

/// Column indices by header name (layout v1, v2 and v3 all supported).
struct Columns {
    date: usize,
    model: usize,
    with_cw: Option<usize>,
    without_cw: Option<usize>,
    cache_read: Option<usize>,
    output: Option<usize>,
    total: Option<usize>,
    cost: Option<usize>,
    kind: Option<usize>,
}

impl Columns {
    fn from_header(h: &csv::StringRecord) -> Option<Self> {
        let find = |names: &[&str]| {
            h.iter().position(|c| {
                let c = c.trim().trim_start_matches('\u{feff}');
                names.iter().any(|n| c.eq_ignore_ascii_case(n))
            })
        };
        Some(Self {
            date: find(&["Date"])?,
            model: find(&["Model"])?,
            with_cw: find(&["Input (w/ Cache Write)", "Input (with Cache Write)"]),
            without_cw: find(&[
                "Input (w/o Cache Write)",
                "Input (without Cache Write)",
                "Input",
            ]),
            cache_read: find(&["Cache Read"]),
            output: find(&["Output Tokens", "Output"]),
            total: find(&["Total Tokens"]),
            cost: find(&["Cost"]),
            kind: find(&["Kind"]),
        })
    }
}

fn num(rec: &csv::StringRecord, i: Option<usize>) -> i64 {
    i.and_then(|i| rec.get(i))
        .map(|s| s.trim().replace(',', ""))
        .and_then(|s| s.parse::<f64>().ok())
        .map(|f| f as i64)
        .unwrap_or(0)
        .max(0)
}

/// `$0.19` → 0.19; `Included`, `-` or empty → None.
fn cost(s: &str) -> Option<f64> {
    let t = s.trim().trim_start_matches('$').replace(',', "");
    t.parse::<f64>().ok().filter(|c| c.is_finite() && *c >= 0.0)
}

/// Parse a Cursor usage CSV. Columns are matched by header name.
///
/// `Input (w/o Cache Write)` → input, `Input (w/ Cache Write)` → cache write, `Cache Read`,
/// `Output Tokens`, `Cost` → reported cost. `Total Tokens` is only a checksum.
pub fn parse_csv(reader: impl Read, out: &mut ParseOutput) -> Result<()> {
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(reader);
    let header = rdr.headers().context("CSV has no header row")?.clone();
    let Some(cols) = Columns::from_header(&header) else {
        bail!("not a Cursor usage export: Date and Model columns are required");
    };
    let mut mismatches = 0;
    for rec in rdr.records() {
        let Ok(rec) = rec else {
            out.skipped.malformed += 1;
            continue;
        };
        let model = rec.get(cols.model).unwrap_or("").trim();
        let date = rec.get(cols.date).unwrap_or("").trim();
        let Some(ts) = parse_ts(date) else {
            out.skipped.malformed += 1;
            continue;
        };
        if model.is_empty() {
            out.skipped.no_usage += 1;
            continue;
        }
        let tokens = Tokens {
            input: num(&rec, cols.without_cw),
            output: num(&rec, cols.output),
            cache_read: num(&rec, cols.cache_read),
            cache_write_5m: num(&rec, cols.with_cw),
            ..Default::default()
        };
        if let Some(t) = cols
            .total
            .and_then(|i| rec.get(i))
            .and_then(|s| s.trim().parse::<i64>().ok())
        {
            if t != tokens.total() {
                mismatches += 1;
            }
        }
        let reported = cols.cost.and_then(|i| rec.get(i)).and_then(cost);
        if tokens.is_zero() && reported.is_none() {
            out.skipped.zero_tokens += 1;
            continue;
        }
        let fields: Vec<&str> = rec.iter().collect();
        let mut e = UsageEvent::new(ID, format!("cursor:csv:{}", short_hash(&fields)), model, ts);
        e.tokens = tokens;
        e.cost_reported = reported;
        e.provider = infer_provider(model).or_else(|| Some("cursor".into()));
        // The export has no session id; group by kind + day so the Sessions screen stays useful.
        let kind = cols.kind.and_then(|i| rec.get(i)).unwrap_or("usage");
        e.session_id = Some(format!(
            "cursor-{}-{}",
            kind.to_ascii_lowercase(),
            date.get(..10).unwrap_or(date)
        ));
        out.events.push(e);
    }
    if mismatches > 0 {
        out.warnings.push(format!(
            "{mismatches} rows where Total Tokens differs from the sum of the columns"
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------- sync (opt-in)
//
// Network sync with cursor.com is compiled only with the `cursor-sync` feature, which is off by
// default and not exposed in the UI: v1 reads Cursor data from the CSV import only.

#[cfg(feature = "cursor-sync")]
/// `state.vscdb` candidates of the Cursor desktop app.
pub fn state_vscdb_candidates(env: &Env) -> Vec<PathBuf> {
    let rel = "Cursor/User/globalStorage/state.vscdb";
    match env.os {
        Os::MacOs => vec![env.home.join("Library/Application Support").join(rel)],
        Os::Windows => vec![env.app_config().join(rel)],
        Os::Linux => vec![
            env.xdg_config().join(rel),
            env.home.join(".config").join(rel),
        ],
    }
}

#[cfg(feature = "cursor-sync")]
/// Read `cursorAuth/accessToken` (read-only). Kept in memory by the caller, never stored.
pub fn read_access_token(state_vscdb: &Path) -> Result<String> {
    let db = crate::sqlite_ro::open(state_vscdb)?;
    let token: String = db
        .query_row(
            "SELECT value FROM ItemTable WHERE key = 'cursorAuth/accessToken'",
            [],
            |r| r.get(0),
        )
        .context("Cursor is not signed in (no access token)")?;
    let token = token.trim().trim_matches('"').to_string();
    if token.is_empty() {
        bail!("Cursor is not signed in (empty access token)");
    }
    if token.starts_with("cursor-safe-storage:") {
        bail!("this Cursor version encrypts its token with the system keychain; use the CSV export instead");
    }
    Ok(token)
}

#[cfg(feature = "cursor-sync")]
fn base64url_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(feature = "cursor-sync")]
/// `WorkosCursorSessionToken` cookie value: `<user id>%3A%3A<jwt>`, user id from the JWT `sub`.
pub fn session_cookie(access_token: &str) -> Result<String> {
    let payload = access_token
        .split('.')
        .nth(1)
        .context("invalid Cursor token")?;
    let bytes = base64url_decode(payload).context("invalid Cursor token payload")?;
    let v: Value = serde_json::from_slice(&bytes).context("invalid Cursor token payload")?;
    let sub = json_str(v.get("sub")).context("Cursor token has no subject")?;
    let start = sub
        .find("user_")
        .context("unexpected Cursor token subject")?;
    let rest = &sub[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    if end <= "user_".len() {
        bail!("unexpected Cursor token subject");
    }
    Ok(format!("{}%3A%3A{access_token}", &rest[..end]))
}

#[cfg(feature = "cursor-sync")]
/// Request body for one page of `POST https://cursor.com/api/dashboard/get-filtered-usage-events`.
pub fn usage_events_request(page: usize, page_size: usize, start_ms: i64, end_ms: i64) -> Value {
    serde_json::json!({
        "startDate": start_ms.to_string(),
        "endDate": end_ms.to_string(),
        "page": page,
        "pageSize": page_size,
    })
}

#[cfg(feature = "cursor-sync")]
/// Events of one response page (`usageEventsDisplay[]`). Returns the events and the advertised
/// total count.
pub fn parse_usage_events(resp: &Value, out: &mut ParseOutput) -> Option<u64> {
    for ev in resp
        .get("usageEventsDisplay")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(model) = json_str(ev.get("model"))
            .map(str::trim)
            .filter(|m| !m.is_empty())
        else {
            out.skipped.no_usage += 1;
            continue;
        };
        let ts = ev.get("timestamp").and_then(|t| {
            json_i64(Some(t)).or_else(|| {
                t.as_str()
                    .and_then(|s| s.parse::<i64>().ok().or_else(|| parse_ts(s)))
            })
        });
        let Some(ts) = ts.filter(|t| *t > 0) else {
            out.skipped.malformed += 1;
            continue;
        };
        let u = ev.get("tokenUsage").cloned().unwrap_or(Value::Null);
        let n = |k: &str| json_i64(u.get(k)).unwrap_or(0).max(0);
        let tokens = Tokens {
            input: n("inputTokens"),
            output: n("outputTokens"),
            cache_read: n("cacheReadTokens"),
            cache_write_5m: n("cacheWriteTokens"),
            ..Default::default()
        };
        let cents = json_f64(ev.get("chargedCents"))
            .or_else(|| json_f64(u.get("totalCents")))
            .filter(|c| c.is_finite() && *c >= 0.0);
        let id = ["id", "usageEventId", "eventId", "requestId"]
            .iter()
            .find_map(|k| json_str(ev.get(*k)));
        let key = match id {
            Some(id) => format!("cursor:api:{id}"),
            None => format!(
                "cursor:api:{}",
                short_hash(&[&ts.to_string(), model, &format!("{tokens:?}")])
            ),
        };
        let mut e = UsageEvent::new(ID, key, model, ts);
        e.tokens = tokens;
        e.cost_reported = cents.map(|c| c / 100.0);
        e.provider = infer_provider(model).or_else(|| Some("cursor".into()));
        e.session_id = json_str(ev.get("conversationId")).map(str::to_string);
        out.events.push(e);
    }
    resp.get("totalUsageEventsCount")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::test_util::fixture;

    #[test]
    fn csv_layouts_by_header() {
        for name in ["usage-v1.csv", "usage-v2.csv", "usage-v3.csv"] {
            let mut out = ParseOutput::default();
            parse_csv(
                std::fs::File::open(fixture(&format!("cursor/{name}"))).unwrap(),
                &mut out,
            )
            .unwrap();
            assert_eq!(out.events.len(), 2, "{name}: {:?}", out.events);
            let e = &out.events[0];
            assert_eq!(
                e.tokens,
                Tokens {
                    input: 775,
                    output: 21282,
                    cache_read: 105891,
                    cache_write_5m: 28342,
                    ..Default::default()
                },
                "{name}"
            );
            assert_eq!(e.cost_reported, Some(0.19), "{name}");
            assert_eq!(e.model_raw, "auto");
            assert_eq!(e.ts, 1_763_058_965_846);
            // "Included" cost → no reported cost, row kept.
            assert_eq!(out.events[1].cost_reported, None, "{name}");
            assert!(out.warnings.is_empty(), "{name}: {:?}", out.warnings);
        }
    }

    #[test]
    fn csv_reimport_is_idempotent() {
        let a = CursorCsv
            .parse_file(&fixture("cursor/usage-v2.csv"), None)
            .unwrap();
        let b = CursorCsv
            .parse_file(&fixture("cursor/usage-v2.csv"), None)
            .unwrap();
        let ka: Vec<_> = a.events.iter().map(|e| &e.dedup_key).collect();
        let kb: Vec<_> = b.events.iter().map(|e| &e.dedup_key).collect();
        assert_eq!(ka, kb);
        assert!(looks_like_cursor_csv(&fixture("cursor/usage-v2.csv")));
    }

    #[cfg(feature = "cursor-sync")]
    #[test]
    fn api_events() {
        let resp: Value = serde_json::from_str(
            r#"{"totalUsageEventsCount":2,"usageEventsDisplay":[
                {"timestamp":"1763058965846","model":"claude-4.5-sonnet","kind":"USAGE_EVENT_KIND_INCLUDED_IN_PRO",
                 "tokenUsage":{"inputTokens":100,"outputTokens":20,"cacheReadTokens":3000,"cacheWriteTokens":400,"totalCents":3.5},
                 "conversationId":"c-1"},
                {"timestamp":"1763058966000","model":""}]}"#,
        )
        .unwrap();
        let mut out = ParseOutput::default();
        assert_eq!(parse_usage_events(&resp, &mut out), Some(2));
        assert_eq!(out.events.len(), 1);
        assert_eq!(out.events[0].cost_reported, Some(0.035));
        assert_eq!(out.events[0].tokens.cache_write_5m, 400);
    }

    #[cfg(feature = "cursor-sync")]
    #[test]
    fn cookie_from_jwt() {
        // {"sub":"auth0|user_01ABC"} base64url-encoded.
        let payload = "eyJzdWIiOiJhdXRoMHx1c2VyXzAxQUJDIn0";
        let token = format!("h.{payload}.s");
        assert_eq!(
            session_cookie(&token).unwrap(),
            format!("user_01ABC%3A%3A{token}")
        );
    }
}
