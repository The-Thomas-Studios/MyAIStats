//! Data export (CSV / JSON of events, sessions and daily rollups), database backup and restore,
//! and "delete all MyAIStats data". Everything here touches only MyAIStats' own files.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use chrono::{TimeZone, Utc};
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params_from_iter, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::query::{tag_list, Filters, Where};
use crate::tz::date_from_day;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Dataset {
    Events,
    Sessions,
    Daily,
    /// Every observation of a limit window.
    LimitWindows,
    /// Resets of limit windows: scheduled, unscheduled and saved.
    Resets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DataFormat {
    Csv,
    Json,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExportResult {
    pub rows: i64,
    pub bytes: i64,
    /// Where the file was written (when a path was given).
    pub path: Option<String>,
    /// The file content (when no path was given, e.g. the browser dev bridge).
    pub content: Option<String>,
}

/// How a column is written: raw value, ISO time from UTC ms, ISO date from a day number, or a
/// project name / path that is masked when project names are hidden.
#[derive(Clone, Copy)]
enum Col {
    Raw,
    Time,
    Date,
    Project,
}

struct Spec {
    from: String,
    cols: Vec<(&'static str, &'static str, Col)>,
    where_: Where,
    order: &'static str,
}

pub use crate::incognito::project_letter;

/// Project name → mask, in the same stable order as incognito mode (first use, then name).
pub fn project_masks(conn: &Connection) -> Result<HashMap<String, String>> {
    Ok(crate::incognito::ranked_projects(conn)?
        .into_iter()
        .enumerate()
        .map(|(i, n)| (n, project_letter(i)))
        .collect())
}

fn event_where(f: &Filters) -> Where {
    let mut parts: Vec<String> = Vec::new();
    let mut params: Vec<SqlValue> = Vec::new();
    if let Some(a) = f.from_day {
        parts.push("day >= ?".into());
        params.push(SqlValue::Integer(a));
    }
    if let Some(b) = f.to_day {
        parts.push("day <= ?".into());
        params.push(SqlValue::Integer(b));
    }
    let mut list = |col: &str, vals: &[String]| {
        if !vals.is_empty() {
            parts.push(format!("{col} IN ({})", vec!["?"; vals.len()].join(",")));
            params.extend(vals.iter().map(|v| SqlValue::Text(v.clone())));
        }
    };
    list("source", &f.sources);
    list("model", &f.models);
    list("COALESCE(project_name, '')", &f.projects);
    list("machine", &f.machines);
    if !f.tags.is_empty() {
        parts.push(format!(
            "EXISTS (SELECT 1 FROM session_tag st WHERE st.source = usage_event.source \
             AND st.session_id = usage_event.session_id AND st.tag_id IN ({}))",
            tag_list(&f.tags)
        ));
    }
    Where {
        from: "usage_event".into(),
        sql: if parts.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", parts.join(" AND "))
        },
        params,
    }
}

const TOKEN_COLS: [(&str, &str, Col); 6] = [
    ("input", "input", Col::Raw),
    ("output", "output", Col::Raw),
    ("reasoning", "reasoning", Col::Raw),
    ("cache_read", "cache_read", Col::Raw),
    ("cache_write_5m", "cache_write_5m", Col::Raw),
    ("cache_write_1h", "cache_write_1h", Col::Raw),
];

/// Limit tables: the tool and day filters (days taken in UTC).
fn limit_where(f: &Filters, ts_col: &str, extra: &str) -> Where {
    let mut parts: Vec<String> = vec![extra.to_string()];
    let mut params: Vec<SqlValue> = Vec::new();
    if let Some(a) = f.from_day {
        parts.push(format!("{ts_col} >= ?"));
        params.push(SqlValue::Integer(a * 86_400_000));
    }
    if let Some(b) = f.to_day {
        parts.push(format!("{ts_col} < ?"));
        params.push(SqlValue::Integer((b + 1) * 86_400_000));
    }
    if !f.sources.is_empty() {
        parts.push(format!(
            "tool IN ({})",
            vec!["?"; f.sources.len()].join(",")
        ));
        params.extend(f.sources.iter().map(|v| SqlValue::Text(v.clone())));
    }
    parts.retain(|p| !p.is_empty());
    Where {
        from: String::new(),
        sql: if parts.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", parts.join(" AND "))
        },
        params,
    }
}

fn spec(d: Dataset, f: &Filters) -> Spec {
    let mut cols: Vec<(&str, &str, Col)> = Vec::new();
    match d {
        Dataset::Events => {
            cols.extend([
                ("time", "ts", Col::Time),
                ("day", "day", Col::Date),
                ("hour", "hour", Col::Raw),
                ("source", "source", Col::Raw),
                ("machine", "machine", Col::Raw),
                ("session_id", "session_id", Col::Raw),
                ("project", "project_name", Col::Project),
                ("project_path", "project_path", Col::Project),
                ("model", "model", Col::Raw),
                ("model_raw", "model_raw", Col::Raw),
            ]);
            cols.extend(TOKEN_COLS);
            cols.extend([
                (
                    "total",
                    "input + output + reasoning + cache_read + cache_write_5m + cache_write_1h",
                    Col::Raw,
                ),
                ("cost_api", "cost_api", Col::Raw),
                ("cost_reported", "cost_reported", Col::Raw),
                ("subagent", "is_subagent", Col::Raw),
            ]);
            Spec {
                from: "usage_event".into(),
                cols,
                where_: event_where(f),
                order: "ts, id",
            }
        }
        Dataset::Sessions => {
            cols.extend([
                ("source", "source", Col::Raw),
                ("session_id", "session_id", Col::Raw),
                ("machine", "machine", Col::Raw),
                ("start", "start_ts", Col::Time),
                ("end", "end_ts", Col::Time),
                ("day", "start_day", Col::Date),
                ("duration_ms", "duration_ms", Col::Raw),
                ("active_ms", "active_ms", Col::Raw),
                ("requests", "events", Col::Raw),
                ("project", "project_name", Col::Project),
                ("project_path", "project_path", Col::Project),
                ("main_model", "main_model", Col::Raw),
            ]);
            cols.extend(TOKEN_COLS);
            cols.extend([
                ("total", "total_tokens", Col::Raw),
                ("cost_api", "cost_api", Col::Raw),
                ("cost_reported", "cost_reported", Col::Raw),
                ("subagents", "has_subagents", Col::Raw),
            ]);
            Spec {
                from: "session".into(),
                cols,
                where_: Where::new(f, true, true),
                order: "start_ts, source, session_id",
            }
        }
        Dataset::Daily => {
            cols.extend([
                ("day", "day", Col::Date),
                ("hour", "hour", Col::Raw),
                ("source", "source", Col::Raw),
                ("model", "model", Col::Raw),
                ("project", "project_name", Col::Project),
                ("machine", "machine", Col::Raw),
                ("requests", "events", Col::Raw),
                ("sessions", "sessions", Col::Raw),
            ]);
            cols.extend(TOKEN_COLS);
            cols.extend([
                (
                    "total",
                    "input + output + reasoning + cache_read + cache_write_5m + cache_write_1h",
                    Col::Raw,
                ),
                ("cost_api", "cost_api", Col::Raw),
                ("cost_reported", "cost_reported", Col::Raw),
            ]);
            let w = Where::new(f, false, true);
            Spec {
                from: w.from.clone(),
                cols,
                where_: w,
                order: "day, hour, source, model, project_name, machine",
            }
        }
        Dataset::LimitWindows => {
            cols.extend([
                ("time", "observed_at", Col::Time),
                ("tool", "tool", Col::Raw),
                ("window", "window", Col::Raw),
                ("used_percent", "used_percent", Col::Raw),
                ("window_minutes", "window_minutes", Col::Raw),
                ("resets_at", "resets_at", Col::Time),
                ("origin", "origin", Col::Raw),
                ("plan", "plan", Col::Raw),
            ]);
            Spec {
                from: "limit_snapshot".into(),
                cols,
                where_: limit_where(f, "observed_at", "is_estimate = 0"),
                order: "observed_at, tool, window, origin",
            }
        }
        Dataset::Resets => {
            cols.extend([
                ("time", "at", Col::Time),
                ("tool", "tool", Col::Raw),
                ("window", "window", Col::Raw),
                ("kind", "kind", Col::Raw),
                ("used_before", "used_before", Col::Raw),
                ("used_after", "used_after", Col::Raw),
                ("expected_at", "expected_at", Col::Time),
                ("value_usd", "value_usd", Col::Raw),
                ("saved_reset", "label", Col::Raw),
            ]);
            Spec {
                from: "limit_reset".into(),
                cols,
                where_: limit_where(f, "at", ""),
                order: "at, tool, window",
            }
        }
    }
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Write `d` as CSV or JSON (an array of objects) to `out`, respecting `f`. With
/// `hide_projects`, project names and paths become "Project A", "Project B"…
pub fn export(
    conn: &Connection,
    d: Dataset,
    fmt: DataFormat,
    f: &Filters,
    hide_projects: bool,
    out: &mut dyn Write,
) -> Result<i64> {
    let s = spec(d, f);
    let masks = if hide_projects {
        Some(project_masks(conn)?)
    } else {
        None
    };
    let select: Vec<String> = s.cols.iter().map(|c| c.1.to_string()).collect();
    // Paths are masked by the project name of the same row.
    let name_idx = s.cols.iter().position(|c| c.0 == "project");
    let sql = format!(
        "SELECT {} FROM {} {} ORDER BY {}",
        select.join(", "),
        s.from,
        s.where_.sql,
        s.order
    );
    let mut st = conn.prepare(&sql)?;
    let mut rows = st.query(params_from_iter(s.where_.params.iter()))?;
    match fmt {
        DataFormat::Csv => {
            let header: Vec<&str> = s.cols.iter().map(|c| c.0).collect();
            writeln!(out, "{}", header.join(","))?;
        }
        DataFormat::Json => out.write_all(b"[")?,
    }
    let mut n = 0i64;
    while let Some(r) = rows.next()? {
        let mut vals: Vec<serde_json::Value> = Vec::with_capacity(s.cols.len());
        let project_name: Option<String> =
            name_idx.and_then(|i| r.get::<_, Option<String>>(i).ok().flatten());
        for (i, (_, _, kind)) in s.cols.iter().enumerate() {
            let v = match r.get_ref(i)? {
                ValueRef::Null => serde_json::Value::Null,
                ValueRef::Integer(x) => match kind {
                    Col::Time => Utc
                        .timestamp_millis_opt(x)
                        .single()
                        .map(|t| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
                        .into(),
                    Col::Date => date_from_day(x).format("%Y-%m-%d").to_string().into(),
                    _ => x.into(),
                },
                ValueRef::Real(x) => {
                    serde_json::Number::from_f64(x).map_or(serde_json::Value::Null, Into::into)
                }
                ValueRef::Text(t) => {
                    let t = String::from_utf8_lossy(t).into_owned();
                    match (kind, &masks) {
                        (Col::Project, Some(m)) => match &project_name {
                            Some(p) if !p.is_empty() => m
                                .get(p)
                                .cloned()
                                .unwrap_or_else(|| "Project ?".into())
                                .into(),
                            _ if t.is_empty() => t.into(),
                            _ => serde_json::Value::Null,
                        },
                        _ => t.into(),
                    }
                }
                ValueRef::Blob(_) => serde_json::Value::Null,
            };
            vals.push(v);
        }
        match fmt {
            DataFormat::Csv => {
                let line: Vec<String> = vals
                    .iter()
                    .map(|v| match v {
                        serde_json::Value::Null => String::new(),
                        serde_json::Value::String(s) => csv_field(s),
                        other => other.to_string(),
                    })
                    .collect();
                writeln!(out, "{}", line.join(","))?;
            }
            DataFormat::Json => {
                let obj: serde_json::Map<String, serde_json::Value> =
                    s.cols.iter().map(|c| c.0.to_string()).zip(vals).collect();
                if n > 0 {
                    out.write_all(b",")?;
                }
                out.write_all(b"\n")?;
                serde_json::to_writer(&mut *out, &obj)?;
            }
        }
        n += 1;
    }
    if fmt == DataFormat::Json {
        out.write_all(if n > 0 { b"\n]\n" } else { b"]\n" })?;
    }
    Ok(n)
}

/// Export to `path` (written atomically) or, without a path, into a string.
pub fn export_to(
    conn: &Connection,
    d: Dataset,
    fmt: DataFormat,
    f: &Filters,
    hide_projects: bool,
    path: Option<&Path>,
) -> Result<ExportResult> {
    let mut buf: Vec<u8> = Vec::new();
    let rows = export(conn, d, fmt, f, hide_projects, &mut buf)?;
    let bytes = buf.len() as i64;
    match path {
        Some(p) => {
            crate::statusline::write_atomic(p, &buf)
                .with_context(|| format!("write {}", p.display()))?;
            Ok(ExportResult {
                rows,
                bytes,
                path: Some(p.to_string_lossy().into()),
                content: None,
            })
        }
        None => Ok(ExportResult {
            rows,
            bytes,
            path: None,
            content: Some(String::from_utf8(buf)?),
        }),
    }
}

// ------------------------------------------------------------------------------- backup

/// Folder for database backups inside the app data folder.
pub fn backups_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("backups")
}

/// Copy the database to `dest` (a consistent snapshot, compacted) with `VACUUM INTO`.
pub fn backup(conn: &Connection, dest: &Path) -> Result<()> {
    if dest.exists() {
        bail!("{} already exists", dest.display());
    }
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    conn.execute("VACUUM INTO ?1", [dest.to_string_lossy()])
        .with_context(|| format!("back up to {}", dest.display()))?;
    Ok(())
}

pub fn backup_name(now_ms: i64) -> String {
    let t = Utc
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_default();
    format!("myaistats-{}.db", t.format("%Y%m%d-%H%M%S"))
}

/// Check that `path` is a MyAIStats database this version can open.
pub fn validate_backup(path: &Path) -> Result<()> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("open {}", path.display()))?;
    let ok: rusqlite::Result<String> = conn.query_row("PRAGMA quick_check", [], |r| r.get(0));
    if ok.as_deref() != Ok("ok") {
        bail!("not a valid SQLite database");
    }
    let has = |t: &str| -> Result<bool> {
        Ok(conn.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [t],
            |r| r.get::<_, i64>(0),
        )? > 0)
    };
    if !(has("usage_event")? && has("daily_rollup")? && has("setting")?) {
        bail!("not a MyAIStats database");
    }
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > crate::db::SCHEMA_VERSION {
        bail!("this backup is from a newer MyAIStats version");
    }
    Ok(())
}

/// Replace the content of `conn`'s database with `src` (page by page, SQLite backup API).
pub fn restore(conn: &mut Connection, src: &Path) -> Result<()> {
    validate_backup(src)?;
    conn.restore(
        rusqlite::MAIN_DB,
        src,
        None::<fn(rusqlite::backup::Progress)>,
    )
    .with_context(|| format!("restore from {}", src.display()))?;
    conn.execute_batch("PRAGMA journal_mode=WAL")?;
    crate::db::migrate(conn)?;
    Ok(())
}

// ------------------------------------------------------------------------------- wipe

/// Delete every row of every MyAIStats table (the schema stays), then compact the file.
pub fn wipe_database(conn: &Connection) -> Result<()> {
    let mut st = conn.prepare(
        "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
    )?;
    let tables: Vec<(String, String)> = st
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    drop(st);
    let virt: Vec<&str> = tables
        .iter()
        .filter(|(_, sql)| sql.to_ascii_uppercase().starts_with("CREATE VIRTUAL"))
        .map(|(n, _)| n.as_str())
        .collect();
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
    for (name, _) in &tables {
        // Shadow tables of full-text indexes are emptied through the index itself.
        if virt.iter().any(|v| name.starts_with(&format!("{v}_"))) {
            continue;
        }
        tx.execute(
            &format!("DELETE FROM \"{}\"", name.replace('"', "\"\"")),
            [],
        )?;
    }
    tx.commit()?;
    conn.execute_batch("VACUUM")?;
    Ok(())
}

/// Folders inside the data dir that MyAIStats creates (removed by "delete all data").
pub const OWN_DIRS: [&str; 3] = ["statusline", "backups", "reports"];

#[cfg(test)]
mod tests;
