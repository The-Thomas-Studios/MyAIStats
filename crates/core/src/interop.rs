//! Interoperability with ccusage and Tokscale JSON (F25).
//!
//! **Import.** These files are aggregates, never raw events. They are stored in
//! `imported_aggregate` and are never added on top of raw data. After every rollup rebuild,
//! [`apply`] places the usable rows into `daily_rollup` (and imported sessions into `session`)
//! under the machine [`MACHINE`]. A row is usable only where MyAIStats has no raw data:
//!
//! - **Daily:** a row is used for a (tool, day) without raw events. When several files cover
//!   the same (tool, day), the earliest imported file wins.
//! - **Session:** a row is listed only when no raw session has its id. Its tokens count on its
//!   last day, only if that (tool, day) is not covered by raw data or a daily import.
//! - **Monthly:** a row is used for a (tool, month) with no raw data and no imported days. It is
//!   placed on the month's first day.
//! - **Undated** (Tokscale model reports): kept and shown as totals only. Without a date they
//!   cannot be placed in time.
//!
//! **Export.** [`export`] writes the current selection in the same shapes: ccusage daily,
//! monthly and session, and Tokscale models, monthly and graph.
//!
//! Field names and shapes follow the tools' own JSON output and tests, ccusage
//! `rust/crates/ccusage-core/src/output` and Tokscale `crates/tokscale-cli/src/main.rs`. Both are
//! MIT, see `THIRD_PARTY_NOTICES.md`.

use std::collections::{HashMap, HashSet};

use anyhow::{bail, Result};
use rusqlite::{params, Connection, Transaction};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::pricing::Price;

mod export;
mod parse;

pub use export::{export, ExportFormat};
pub use parse::{parse, tool_id, ParseOptions};

/// Machine name of imported rows in `daily_rollup` and `session`.
pub const MACHINE: &str = "@import";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Origin {
    Ccusage,
    Tokscale,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Ccusage => "ccusage",
            Origin::Tokscale => "tokscale",
        }
    }
    fn from_str(s: &str) -> Origin {
        if s == "tokscale" {
            Origin::Tokscale
        } else {
            Origin::Ccusage
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Kind {
    Daily,
    Session,
    Monthly,
    Undated,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Daily => "daily",
            Kind::Session => "session",
            Kind::Monthly => "monthly",
            Kind::Undated => "undated",
        }
    }
    fn from_str(s: &str) -> Kind {
        match s {
            "daily" => Kind::Daily,
            "session" => Kind::Session,
            "monthly" => Kind::Monthly,
            _ => Kind::Undated,
        }
    }
}

/// One aggregate row: one tool, one model, one day / month / session (or undated).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AggRow {
    pub kind: Option<Kind>,
    /// Date, month or session id as written in the file.
    pub key: String,
    /// Local day: the date, the month's first day, or the session's last day.
    pub day: Option<i64>,
    pub source: String,
    pub model: String,
    pub project_path: String,
    pub session_id: String,
    pub start_ts: Option<i64>,
    pub end_ts: Option<i64>,
    pub input: i64,
    pub output: i64,
    pub reasoning: i64,
    pub cache_read: i64,
    pub cache_write_5m: i64,
    pub cache_write_1h: i64,
    pub cost: f64,
    pub messages: i64,
}

impl AggRow {
    pub fn tokens(&self) -> i64 {
        self.input
            + self.output
            + self.reasoning
            + self.cache_read
            + self.cache_write_5m
            + self.cache_write_1h
    }
    fn kind(&self) -> Kind {
        self.kind.unwrap_or(Kind::Undated)
    }
}

/// A parsed file.
#[derive(Debug, Clone, Default)]
pub struct Parsed {
    pub origin: Option<Origin>,
    /// Human-readable format, e.g. `ccusage daily` or `tokscale graph`.
    pub format: String,
    pub rows: Vec<AggRow>,
    /// Price overrides (Tokscale custom pricing).
    pub prices: Vec<(String, Price)>,
    /// Totals the file states about itself, when it has them.
    pub file_tokens: Option<i64>,
    pub file_cost: Option<f64>,
    /// The file does not say which tool it is about (single-tool ccusage reports).
    pub needs_tool: bool,
}

/// Token and cost sums of a group of rows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Sums {
    pub rows: i64,
    pub tokens: i64,
    pub cost: f64,
}

impl Sums {
    fn add(&mut self, r: &AggRow) {
        self.rows += 1;
        self.tokens += r.tokens();
        self.cost += r.cost;
    }
}

/// What importing a file would do (or did).
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportPreview {
    pub origin: Option<Origin>,
    pub format: String,
    /// Everything in the file.
    pub total: Sums,
    pub file_tokens: Option<i64>,
    pub file_cost: Option<f64>,
    /// Rows that will count in the dashboards.
    pub added: Sums,
    /// Imported sessions whose tokens are already counted by other data (listed only).
    pub sessions_listed: Sums,
    /// Skipped: MyAIStats has raw data for that tool and day, month or session.
    pub covered: Sums,
    /// Skipped: another imported file already covers it.
    pub overlap: Sums,
    /// Rows identical to ones already imported.
    pub duplicate: Sums,
    /// Rows without a date (kept as totals, not placed in time).
    pub undated: Sums,
    /// Date range of the dated rows.
    pub from_day: Option<i64>,
    pub to_day: Option<i64>,
    pub tools: Vec<String>,
    pub prices: usize,
    /// The file does not say which tool it is about: the user picks one (`tool`).
    pub needs_tool: bool,
}

/// An imported file.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportBatch {
    pub id: i64,
    pub origin: Origin,
    pub format: String,
    pub file_name: String,
    pub imported_at: i64,
    pub total: Sums,
    /// What currently counts in the dashboards.
    pub used: Sums,
    pub undated: Sums,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    /// Counted in the rollups (and listed, for sessions).
    Use,
    /// A session listed without adding its tokens.
    ListOnly,
    Covered,
    Overlap,
    Undated,
}

/// Raw data that imports must not overlap.
#[derive(Default)]
struct Raw {
    days: HashSet<(String, i64)>,
    any_days: HashSet<i64>,
    /// (tool, month start) with raw data, and months with raw data of any tool.
    months: HashSet<(String, i64)>,
    any_months: HashSet<i64>,
    sessions: HashSet<(String, String)>,
}

fn month_start(day: i64) -> i64 {
    use chrono::Datelike;
    let d = crate::tz::date_from_day(day);
    day - (d.day() as i64 - 1)
}

/// Tokscale monthly reports name no tool; such rows use this id.
pub const UNKNOWN_TOOL: &str = "other";

fn raw_coverage(conn: &Connection) -> Result<Raw> {
    let mut raw = Raw::default();
    let mut st =
        conn.prepare("SELECT DISTINCT source, day FROM daily_rollup WHERE machine <> ?1")?;
    for r in st.query_map([MACHINE], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })? {
        let (s, d) = r?;
        let m = month_start(d);
        raw.months.insert((s.clone(), m));
        raw.any_months.insert(m);
        raw.any_days.insert(d);
        raw.days.insert((s, d));
    }
    let mut st = conn.prepare("SELECT source, session_id FROM session WHERE machine <> ?1")?;
    for r in st.query_map([MACHINE], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        raw.sessions.insert(r?);
    }
    Ok(raw)
}

/// Decide for every row (in batch order) whether it is used. `rows` are `(batch, row)`.
fn plan(rows: &[(i64, AggRow)], raw: &Raw) -> Vec<Decision> {
    let mut out = vec![Decision::Undated; rows.len()];
    let mut day_owner: HashMap<(String, i64), i64> = HashMap::new();
    let mut session_days: HashSet<(String, i64)> = HashSet::new();
    let mut seen_sessions: HashSet<(String, String)> = HashSet::new();
    let mut month_owner: HashMap<(String, i64), i64> = HashMap::new();
    let mut imported_months: HashSet<(String, i64)> = HashSet::new();

    for (i, (batch, r)) in rows.iter().enumerate() {
        if r.kind() != Kind::Daily {
            continue;
        }
        let Some(day) = r.day else { continue };
        let k = (r.source.clone(), day);
        let raw_hit = if r.source == UNKNOWN_TOOL {
            raw.any_days.contains(&day)
        } else {
            raw.days.contains(&k)
        };
        out[i] = if raw_hit {
            Decision::Covered
        } else {
            match day_owner.get(&k) {
                Some(b) if b != batch => Decision::Overlap,
                _ => {
                    day_owner.insert(k, *batch);
                    imported_months.insert((r.source.clone(), month_start(day)));
                    Decision::Use
                }
            }
        };
    }
    for (i, (_, r)) in rows.iter().enumerate() {
        if r.kind() != Kind::Session {
            continue;
        }
        let k = (r.source.clone(), r.session_id.clone());
        out[i] = if raw.sessions.contains(&k) {
            Decision::Covered
        } else if seen_sessions.contains(&k) && !rows_same_session_batch(rows, i) {
            Decision::Overlap
        } else {
            seen_sessions.insert(k);
            match r.day {
                Some(day)
                    if !raw.days.contains(&(r.source.clone(), day))
                        && !day_owner.contains_key(&(r.source.clone(), day)) =>
                {
                    session_days.insert((r.source.clone(), day));
                    imported_months.insert((r.source.clone(), month_start(day)));
                    Decision::Use
                }
                _ => Decision::ListOnly,
            }
        };
    }
    for (i, (batch, r)) in rows.iter().enumerate() {
        if r.kind() != Kind::Monthly {
            continue;
        }
        let Some(day) = r.day else { continue };
        let m = month_start(day);
        let k = (r.source.clone(), m);
        let raw_hit = if r.source == UNKNOWN_TOOL {
            raw.any_months.contains(&m)
        } else {
            raw.months.contains(&k)
        };
        out[i] = if raw_hit {
            Decision::Covered
        } else if imported_months.contains(&k)
            || (r.source == UNKNOWN_TOOL && imported_months.iter().any(|(_, mm)| *mm == m))
        {
            Decision::Overlap
        } else {
            match month_owner.get(&k) {
                Some(b) if b != batch => Decision::Overlap,
                _ => {
                    month_owner.insert(k, *batch);
                    Decision::Use
                }
            }
        };
    }
    out
}

/// A session split over several model rows of the same batch is one session, not an overlap.
fn rows_same_session_batch(rows: &[(i64, AggRow)], i: usize) -> bool {
    let (batch, r) = &rows[i];
    rows[..i].iter().any(|(b, o)| {
        b == batch
            && o.kind() == Kind::Session
            && o.source == r.source
            && o.session_id == r.session_id
    })
}

const ROW_COLS: &str = "kind, key, day, source, model, project_path, session_id, start_ts, end_ts,
    input, output, reasoning, cache_read, cache_write_5m, cache_write_1h, cost, messages";

fn row_from(r: &rusqlite::Row, at: usize) -> rusqlite::Result<AggRow> {
    Ok(AggRow {
        kind: Some(Kind::from_str(&r.get::<_, String>(at)?)),
        key: r.get(at + 1)?,
        day: r.get(at + 2)?,
        source: r.get(at + 3)?,
        model: r.get(at + 4)?,
        project_path: r.get(at + 5)?,
        session_id: r.get(at + 6)?,
        start_ts: r.get(at + 7)?,
        end_ts: r.get(at + 8)?,
        input: r.get(at + 9)?,
        output: r.get(at + 10)?,
        reasoning: r.get(at + 11)?,
        cache_read: r.get(at + 12)?,
        cache_write_5m: r.get(at + 13)?,
        cache_write_1h: r.get(at + 14)?,
        cost: r.get(at + 15)?,
        messages: r.get(at + 16)?,
    })
}

fn stored(conn: &Connection) -> Result<Vec<(i64, AggRow)>> {
    let mut st = conn.prepare(&format!(
        "SELECT batch, {ROW_COLS} FROM imported_aggregate ORDER BY batch, id"
    ))?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, row_from(r, 1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn has_imports(conn: &Connection) -> Result<bool> {
    Ok(conn
        .query_row("SELECT EXISTS(SELECT 1 FROM imported_aggregate)", [], |r| {
            r.get(0)
        })
        .unwrap_or(false))
}

/// Project name from a path or a Claude-style encoded directory (`-home-demo-project-a`).
fn project_name(path: &str) -> String {
    let p = path.trim_end_matches(['/', '\\']);
    if p.is_empty() {
        return String::new();
    }
    if p.contains('/') || p.contains('\\') {
        return p.rsplit(['/', '\\']).next().unwrap_or(p).to_string();
    }
    p.trim_matches('-').to_string()
}

/// Take every imported row out of the rollups and sessions.
fn clear(tx: &Transaction) -> Result<()> {
    tx.execute("DELETE FROM daily_rollup WHERE machine = ?1", [MACHINE])?;
    tx.execute("DELETE FROM session WHERE machine = ?1", [MACHINE])?;
    Ok(())
}

/// Re-place imported rows after the rollups changed. Cheap when nothing was imported.
pub fn apply(tx: &Transaction) -> Result<()> {
    if !has_imports(tx)? {
        return Ok(());
    }
    clear(tx)?;
    let raw = raw_coverage(tx)?;
    let rows = stored(tx)?;
    let decisions = plan(&rows, &raw);
    {
        let mut ins = tx.prepare(
            "INSERT INTO daily_rollup(day, hour, dow, source, model, project_name, machine, events, sessions,
                input, output, reasoning, cache_read, cache_write_5m, cache_write_1h,
                cost_api, cost_reported, cost_best, unpriced_events)
             VALUES (?1, -1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?15, ?15, 0)",
        )?;
        for ((_, r), d) in rows.iter().zip(&decisions) {
            let Some(day) = r.day else { continue };
            if *d != Decision::Use {
                continue;
            }
            ins.execute(params![
                day,
                (day + 3).rem_euclid(7),
                r.source,
                r.model,
                project_name(&r.project_path),
                MACHINE,
                r.messages,
                i64::from(r.kind() == Kind::Session),
                r.input,
                r.output,
                r.reasoning,
                r.cache_read,
                r.cache_write_5m,
                r.cache_write_1h,
                r.cost,
            ])?;
        }
    }
    // Imported sessions: one row per (tool, session), models merged.
    let mut sessions: HashMap<(String, String), AggRow> = HashMap::new();
    let mut main_model: HashMap<(String, String), (i64, String)> = HashMap::new();
    for ((_, r), d) in rows.iter().zip(&decisions) {
        if r.kind() != Kind::Session || !matches!(d, Decision::Use | Decision::ListOnly) {
            continue;
        }
        let k = (r.source.clone(), r.session_id.clone());
        let m = main_model.entry(k.clone()).or_insert((-1, String::new()));
        if r.tokens() > m.0 {
            *m = (r.tokens(), r.model.clone());
        }
        let s = sessions.entry(k).or_insert_with(|| AggRow {
            start_ts: r.start_ts,
            end_ts: r.end_ts,
            project_path: r.project_path.clone(),
            day: r.day,
            ..Default::default()
        });
        s.input += r.input;
        s.output += r.output;
        s.reasoning += r.reasoning;
        s.cache_read += r.cache_read;
        s.cache_write_5m += r.cache_write_5m;
        s.cache_write_1h += r.cache_write_1h;
        s.cost += r.cost;
        s.messages += r.messages;
        s.start_ts = match (s.start_ts, r.start_ts) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        s.end_ts = match (s.end_ts, r.end_ts) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
    }
    if !sessions.is_empty() {
        let mut ins = tx.prepare(
            "INSERT OR IGNORE INTO session(source, session_id, machine, start_ts, end_ts, duration_ms, active_ms, events,
                input, output, reasoning, cache_read, cache_write_5m, cache_write_1h, total_tokens,
                cost_api, cost_reported, cost_best, main_model, project_path, project_name, start_day, has_subagents)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?15, ?15, ?16, ?17, ?18, ?19, 0)",
        )?;
        tx.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS dirty_session(source TEXT, session_id TEXT, PRIMARY KEY(source, session_id));
             DELETE FROM dirty_session;",
        )?;
        let mut dirty = tx.prepare("INSERT OR IGNORE INTO dirty_session VALUES(?1, ?2)")?;
        for ((source, sid), s) in &sessions {
            let end = s.end_ts.or(s.start_ts).unwrap_or(0);
            let start = s.start_ts.unwrap_or(end);
            let start_day = s.day.map(|d| d - (end - start) / 86_400_000).unwrap_or(0);
            let path = (!s.project_path.is_empty()).then(|| s.project_path.clone());
            let name = path.as_deref().map(project_name);
            ins.execute(params![
                source,
                sid,
                MACHINE,
                start,
                end,
                (end - start).max(0),
                s.messages,
                s.input,
                s.output,
                s.reasoning,
                s.cache_read,
                s.cache_write_5m,
                s.cache_write_1h,
                s.tokens(),
                s.cost,
                main_model
                    .get(&(source.clone(), sid.clone()))
                    .map(|m| m.1.clone()),
                path,
                name,
                start_day,
            ])?;
            dirty.execute(params![source, sid])?;
        }
        tx.execute_batch(crate::db::SEARCH_REFRESH_SQL)?;
    }
    Ok(())
}

fn summarize(rows: &[(i64, AggRow)], decisions: &[Decision], batch: i64, p: &mut ImportPreview) {
    let mut tools: Vec<String> = Vec::new();
    for ((b, r), d) in rows.iter().zip(decisions) {
        if *b != batch {
            continue;
        }
        p.total.add(r);
        match d {
            Decision::Use => p.added.add(r),
            Decision::ListOnly => p.sessions_listed.add(r),
            Decision::Covered => p.covered.add(r),
            Decision::Overlap => p.overlap.add(r),
            Decision::Undated => p.undated.add(r),
        }
        if let Some(day) = r.day {
            p.from_day = Some(p.from_day.map_or(day, |x| x.min(day)));
            p.to_day = Some(p.to_day.map_or(day, |x| x.max(day)));
        }
        if !tools.contains(&r.source) {
            tools.push(r.source.clone());
        }
    }
    tools.sort();
    p.tools = tools;
}

fn same_numbers(a: &AggRow, b: &AggRow) -> bool {
    a.input == b.input
        && a.output == b.output
        && a.reasoning == b.reasoning
        && a.cache_read == b.cache_read
        && a.cache_write_5m == b.cache_write_5m
        && a.cache_write_1h == b.cache_write_1h
        && (a.cost - b.cost).abs() < 1e-9
        && a.messages == b.messages
        && a.day == b.day
}

fn identity(
    origin: Origin,
    r: &AggRow,
) -> (String, String, String, String, String, String, String) {
    (
        origin.as_str().to_string(),
        r.kind().as_str().to_string(),
        r.key.clone(),
        r.source.clone(),
        r.model.clone(),
        r.project_path.clone(),
        r.session_id.clone(),
    )
}

/// What importing `p` would do, without changing anything.
pub fn preview(conn: &Connection, p: &Parsed) -> Result<ImportPreview> {
    let origin = p.origin.unwrap_or(Origin::Ccusage);
    let mut existing = stored_with_origin(conn)?;
    let known: HashMap<_, AggRow> = existing
        .iter()
        .map(|(o, _, r)| (identity(*o, r), r.clone()))
        .collect();
    let mut out = ImportPreview {
        origin: p.origin,
        format: p.format.clone(),
        file_tokens: p.file_tokens,
        file_cost: p.file_cost,
        prices: p.prices.len(),
        ..Default::default()
    };
    // Rows identical to stored ones change nothing; the rest are planned as a new batch.
    let new_batch = i64::MAX;
    let mut fresh = Vec::new();
    for r in &p.rows {
        match known.get(&identity(origin, r)) {
            Some(old) if same_numbers(old, r) => {
                out.total.add(r);
                out.duplicate.add(r);
            }
            _ => fresh.push(r.clone()),
        }
    }
    // A changed row replaces the stored one.
    existing.retain(|(o, _, r)| !fresh.iter().any(|n| identity(origin, n) == identity(*o, r)));
    let mut rows: Vec<(i64, AggRow)> = existing.into_iter().map(|(_, b, r)| (b, r)).collect();
    rows.extend(fresh.into_iter().map(|r| (new_batch, r)));
    let raw = raw_coverage(conn)?;
    let decisions = plan(&rows, &raw);
    let dup = (out.total.clone(), out.duplicate.clone());
    summarize(&rows, &decisions, new_batch, &mut out);
    out.total.rows += dup.0.rows;
    out.total.tokens += dup.0.tokens;
    out.total.cost += dup.0.cost;
    out.duplicate = dup.1;
    if out.tools.is_empty() {
        let mut t: Vec<String> = p.rows.iter().map(|r| r.source.clone()).collect();
        t.sort();
        t.dedup();
        out.tools = t;
    }
    Ok(out)
}

fn stored_with_origin(conn: &Connection) -> Result<Vec<(Origin, i64, AggRow)>> {
    let mut st = conn.prepare(&format!(
        "SELECT origin, batch, {ROW_COLS} FROM imported_aggregate ORDER BY batch, id"
    ))?;
    let rows = st.query_map([], |r| {
        Ok((
            Origin::from_str(&r.get::<_, String>(0)?),
            r.get::<_, i64>(1)?,
            row_from(r, 2)?,
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Store `p` as a new batch and re-place imports. Returns the preview of what happened.
/// Price overrides in the file are returned by the caller's own handling (see the API).
pub fn import(tx: &Transaction, p: &Parsed, file_name: &str, now: i64) -> Result<ImportPreview> {
    if p.rows.is_empty() && p.prices.is_empty() {
        bail!("nothing to import");
    }
    let before = preview(tx, p)?;
    let origin = p.origin.unwrap_or(Origin::Ccusage);
    if !p.rows.is_empty() {
        tx.execute(
            "INSERT INTO import_batch(origin, format, file_name, imported_at) VALUES (?1, ?2, ?3, ?4)",
            params![origin.as_str(), p.format, file_name, now],
        )?;
        let batch = tx.last_insert_rowid();
        let mut ins = tx.prepare(&format!(
            "INSERT INTO imported_aggregate(batch, origin, {ROW_COLS})
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)
             ON CONFLICT(origin, kind, key, source, model, project_path, session_id) DO UPDATE SET
                day = excluded.day, start_ts = excluded.start_ts, end_ts = excluded.end_ts,
                input = excluded.input, output = excluded.output, reasoning = excluded.reasoning,
                cache_read = excluded.cache_read, cache_write_5m = excluded.cache_write_5m,
                cache_write_1h = excluded.cache_write_1h, cost = excluded.cost, messages = excluded.messages
             WHERE input <> excluded.input OR output <> excluded.output OR reasoning <> excluded.reasoning
                OR cache_read <> excluded.cache_read OR cache_write_5m <> excluded.cache_write_5m
                OR cache_write_1h <> excluded.cache_write_1h OR abs(cost - excluded.cost) > 1e-9
                OR messages <> excluded.messages OR day IS NOT excluded.day"
        ))?;
        for r in &p.rows {
            ins.execute(params![
                batch,
                origin.as_str(),
                r.kind().as_str(),
                r.key,
                r.day,
                r.source,
                r.model,
                r.project_path,
                r.session_id,
                r.start_ts,
                r.end_ts,
                r.input,
                r.output,
                r.reasoning,
                r.cache_read,
                r.cache_write_5m,
                r.cache_write_1h,
                r.cost,
                r.messages,
            ])?;
        }
        // A file that only repeated known rows leaves an empty batch behind: drop it.
        tx.execute(
            "DELETE FROM import_batch WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM imported_aggregate WHERE batch = ?1)",
            [batch],
        )?;
    }
    apply(tx)?;
    Ok(before)
}

/// Imported files with what each contributes now.
pub fn batches(conn: &Connection) -> Result<Vec<ImportBatch>> {
    let rows = stored(conn)?;
    let decisions = if rows.is_empty() {
        Vec::new()
    } else {
        plan(&rows, &raw_coverage(conn)?)
    };
    let mut st = conn.prepare(
        "SELECT id, origin, format, file_name, imported_at FROM import_batch ORDER BY id DESC",
    )?;
    let list = st.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for b in list {
        let (id, origin, format, file_name, imported_at) = b?;
        let mut p = ImportPreview::default();
        summarize(&rows, &decisions, id, &mut p);
        out.push(ImportBatch {
            id,
            origin: Origin::from_str(&origin),
            format,
            file_name,
            imported_at,
            total: p.total,
            used: Sums {
                rows: p.added.rows + p.sessions_listed.rows,
                tokens: p.added.tokens,
                cost: p.added.cost,
            },
            undated: p.undated,
        });
    }
    Ok(out)
}

/// Remove an imported file and re-place the rest.
pub fn remove(tx: &Transaction, id: i64) -> Result<()> {
    tx.execute("DELETE FROM imported_aggregate WHERE batch = ?1", [id])?;
    tx.execute("DELETE FROM import_batch WHERE id = ?1", [id])?;
    clear(tx)?;
    apply(tx)
}

/// Read a file's JSON text and parse it.
pub fn parse_text(text: &str, b: &crate::tz::Bucketer, opts: &ParseOptions) -> Result<Parsed> {
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| anyhow::anyhow!("not a JSON file: {e}"))?;
    parse(&v, b, opts)
}

#[cfg(test)]
mod tests;
