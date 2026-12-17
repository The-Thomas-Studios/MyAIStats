//! Dashboard queries. Everything except session details reads the hourly `daily_rollup` and the
//! materialised `session` tables, so the UI stays fast on millions of events.
//!
//! Days are local day numbers (days since 1970-01-01 in the user's time zone).

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use chrono::Datelike;
use rusqlite::types::Value as SqlValue;
use rusqlite::{params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::tz::{date_from_day, day_number};

mod manage;
mod patterns;
mod sessions;
pub use manage::*;
pub use patterns::*;
pub use sessions::*;

#[cfg(test)]
mod tests;

// ------------------------------------------------------------------------------- inputs

/// Filters shared by every screen. Empty lists mean "all".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export, optional_fields)]
pub struct Filters {
    pub from_day: Option<i64>,
    pub to_day: Option<i64>,
    pub sources: Vec<String>,
    pub models: Vec<String>,
    pub projects: Vec<String>,
    pub machines: Vec<String>,
    /// Tag ids: only sessions with any of these tags.
    pub tags: Vec<i64>,
    /// Account ids: only sessions of these accounts (see `accounts`).
    pub accounts: Vec<i64>,
    /// A prepared rollup of the sessions that pass the tag and account filters
    /// ([`prepare_tag_rollup`]); without it these filters read the events directly.
    #[serde(skip)]
    #[ts(skip)]
    pub tag_table: Option<String>,
}

/// Which cost totals use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum CostMode {
    /// API-equivalent everywhere (default: tools are comparable).
    #[default]
    Api,
    /// Only what tools reported themselves.
    Reported,
    /// Reported where available, API-equivalent elsewhere.
    Best,
}

impl CostMode {
    pub(crate) fn col(self) -> &'static str {
        match self {
            CostMode::Api => "cost_api",
            CostMode::Reported => "cost_reported",
            CostMode::Best => "cost_best",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Granularity {
    Day,
    Week,
    Month,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Dimension {
    Source,
    Model,
    Project,
    Machine,
}

impl Dimension {
    fn rollup_col(self) -> &'static str {
        match self {
            Dimension::Source => "source",
            Dimension::Model => "model",
            Dimension::Project => "project_name",
            Dimension::Machine => "machine",
        }
    }
    fn session_col(self) -> &'static str {
        match self {
            Dimension::Source => "source",
            Dimension::Model => "main_model",
            Dimension::Project => "COALESCE(project_name, '')",
            Dimension::Machine => "machine",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Metric {
    Tokens,
    Cost,
    Events,
}

/// Display preferences that change bucketing.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Calendar {
    /// Local day number of "today".
    pub today: i64,
    /// Weeks start on Monday (else Sunday).
    pub week_starts_monday: bool,
}

// ------------------------------------------------------------------------------- outputs

/// Disjoint token buckets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TokenSums {
    pub input: i64,
    pub output: i64,
    pub reasoning: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub total: i64,
}

impl TokenSums {
    fn from_row(r: &rusqlite::Row, at: usize) -> rusqlite::Result<Self> {
        let g = |i: usize| -> rusqlite::Result<i64> {
            Ok(r.get::<_, Option<i64>>(at + i)?.unwrap_or(0))
        };
        let (input, output, reasoning, cache_read, cache_write) =
            (g(0)?, g(1)?, g(2)?, g(3)?, g(4)?);
        Ok(Self {
            input,
            output,
            reasoning,
            cache_read,
            cache_write,
            total: input + output + reasoning + cache_read + cache_write,
        })
    }
    pub fn add(&mut self, o: &TokenSums) {
        self.input += o.input;
        self.output += o.output;
        self.reasoning += o.reasoning;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
        self.total += o.total;
    }
}

/// SQL select list for [`TokenSums::from_row`].
const TOKEN_SUMS: &str =
    "sum(input), sum(output), sum(reasoning), sum(cache_read), sum(cache_write_5m + cache_write_1h)";
const TOTAL_EXPR: &str =
    "(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h)";

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Totals {
    pub tokens: TokenSums,
    pub cost: f64,
    pub events: i64,
    pub unpriced_events: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FacetItem {
    pub id: String,
    pub tokens: i64,
    pub cost: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Facets {
    pub sources: Vec<FacetItem>,
    pub models: Vec<FacetItem>,
    pub projects: Vec<FacetItem>,
    pub machines: Vec<FacetItem>,
    pub min_day: Option<i64>,
    pub max_day: Option<i64>,
    pub total_events: i64,
}

// ------------------------------------------------------------------------------- SQL helpers

/// WHERE clause and parameters for the rollup table (or the session table with
/// `for_sessions`).
#[derive(Debug, Clone)]
pub struct Where {
    /// The table to read: `daily_rollup`, or a rollup-shaped subquery over the events of tagged
    /// sessions when a tag filter is set.
    pub from: String,
    pub sql: String,
    pub params: Vec<SqlValue>,
}

/// Conditions that keep a session by its tags and account, for a row whose source and session
/// id are the SQL expressions `src` and `sid`. Ids are integers, so they are inlined.
pub(crate) fn session_conds(f: &Filters, src: &str, sid: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !f.tags.is_empty() {
        out.push(format!(
            "EXISTS (SELECT 1 FROM session_tag st WHERE st.source = {src} \
             AND st.session_id = {sid} AND st.tag_id IN ({}))",
            tag_list(&f.tags)
        ));
    }
    if !f.accounts.is_empty() {
        out.push(format!(
            "EXISTS (SELECT 1 FROM session_account sa WHERE sa.source = {src} \
             AND sa.session_id = {sid} AND sa.account_id IN ({}))",
            tag_list(&f.accounts)
        ));
    }
    out
}

/// Whether the filters keep only some sessions (tags or accounts).
pub fn by_session(f: &Filters) -> bool {
    !f.tags.is_empty() || !f.accounts.is_empty()
}

/// Conditions on `usage_event` for the filters, tags and accounts included.
pub fn event_where(f: &Filters) -> Where {
    event_where_as(f, "usage_event")
}

/// [`event_where`] for `usage_event` read under the alias `alias`.
pub fn event_where_as(f: &Filters, alias: &str) -> Where {
    let mut w = Where::new(f, false, true);
    for c in session_conds(
        f,
        &format!("{alias}.source"),
        &format!("{alias}.session_id"),
    ) {
        w = w.and(&c, []);
    }
    w
}

/// Rollup-shaped rows over the events of the sessions that pass the tag and account filters.
fn tag_rollup_sql(f: &Filters) -> String {
    let conds = session_conds(f, "e.source", "e.session_id").join(" AND ");
    format!(
        "SELECT day, hour, dow, source, model, COALESCE(project_name, '') AS project_name, machine,
            count(*) AS events, count(DISTINCT session_id) AS sessions,
            sum(input) AS input, sum(output) AS output, sum(reasoning) AS reasoning,
            sum(cache_read) AS cache_read, sum(cache_write_5m) AS cache_write_5m,
            sum(cache_write_1h) AS cache_write_1h, sum(COALESCE(cost_api, 0)) AS cost_api,
            sum(COALESCE(cost_reported, 0)) AS cost_reported,
            sum(COALESCE(cost_reported, cost_api, 0)) AS cost_best,
            sum(CASE WHEN cost_api IS NULL THEN 1 ELSE 0 END) AS unpriced_events
         FROM usage_event e
         WHERE {conds}
         GROUP BY day, hour, dow, source, model, COALESCE(project_name, ''), machine"
    )
}

/// Build (or reuse) a temporary rollup of the sessions that pass the tag and account filters,
/// so every query of a dashboard doesn't re-aggregate the events. Each set of tags and accounts
/// has its own table, rebuilt when another connection committed (`PRAGMA data_version`).
/// Returns the table name.
pub fn prepare_tag_rollup(conn: &Connection, f: &Filters) -> Result<String> {
    let norm = |v: &[i64]| {
        let mut ids = v.to_vec();
        ids.sort_unstable();
        ids.dedup();
        ids
    };
    let key = Filters {
        tags: norm(&f.tags),
        accounts: norm(&f.accounts),
        ..Filters::default()
    };
    let part = |ids: &[i64]| {
        ids.iter()
            .map(|i| i.to_string().replace('-', "m"))
            .collect::<Vec<_>>()
            .join("_")
    };
    let name = format!("tag_rollup_{}_a_{}", part(&key.tags), part(&key.accounts));
    let version: i64 = conn.query_row("PRAGMA data_version", [], |r| r.get(0))?;
    conn.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS tag_rollup_key(name TEXT PRIMARY KEY, version INTEGER)",
    )?;
    let current: Option<i64> = conn
        .query_row(
            "SELECT version FROM temp.tag_rollup_key WHERE name = ?1",
            [&name],
            |r| r.get(0),
        )
        .optional()?;
    if current != Some(version) {
        let n: i64 =
            conn.query_row("SELECT count(*) FROM temp.tag_rollup_key", [], |r| r.get(0))?;
        if n >= 16 {
            // Too many sets: start over.
            let mut st = conn.prepare("SELECT name FROM temp.tag_rollup_key")?;
            let names: Vec<String> = st
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for old in names {
                conn.execute_batch(&format!("DROP TABLE IF EXISTS temp.{old}"))?;
            }
            conn.execute("DELETE FROM temp.tag_rollup_key", [])?;
        }
        conn.execute_batch(&format!(
            "DROP TABLE IF EXISTS temp.{name};
             CREATE TEMP TABLE {name} AS {};
             CREATE INDEX temp.ix_{name} ON {name}(day);",
            tag_rollup_sql(&key)
        ))?;
        conn.execute(
            "INSERT OR REPLACE INTO temp.tag_rollup_key VALUES(?1, ?2)",
            rusqlite::params![name, version],
        )?;
    }
    Ok(format!("temp.{name}"))
}

/// Tag ids as a SQL list (integers only, so they can be inlined).
pub(crate) fn tag_list(tags: &[i64]) -> String {
    tags.iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

impl Where {
    pub fn new(f: &Filters, for_sessions: bool, with_dates: bool) -> Self {
        let mut parts: Vec<String> = Vec::new();
        let mut params: Vec<SqlValue> = Vec::new();
        let day = if for_sessions { "start_day" } else { "day" };
        if with_dates {
            if let Some(a) = f.from_day {
                parts.push(format!("{day} >= ?"));
                params.push(SqlValue::Integer(a));
            }
            if let Some(b) = f.to_day {
                parts.push(format!("{day} <= ?"));
                params.push(SqlValue::Integer(b));
            }
        }
        let mut list = |col: &str, vals: &[String]| {
            if !vals.is_empty() {
                parts.push(format!("{col} IN ({})", vec!["?"; vals.len()].join(",")));
                params.extend(vals.iter().map(|v| SqlValue::Text(v.clone())));
            }
        };
        list("source", &f.sources);
        list(if for_sessions { "main_model" } else { "model" }, &f.models);
        list(
            if for_sessions {
                "COALESCE(project_name, '')"
            } else {
                "project_name"
            },
            &f.projects,
        );
        list("machine", &f.machines);
        let mut from = "daily_rollup".to_string();
        if by_session(f) {
            if for_sessions {
                parts.extend(session_conds(f, "session.source", "session.session_id"));
            } else {
                from = f
                    .tag_table
                    .clone()
                    .unwrap_or_else(|| format!("({})", tag_rollup_sql(f)));
            }
        }
        let sql = if parts.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", parts.join(" AND "))
        };
        Self { from, sql, params }
    }

    /// A copy with one more condition.
    pub fn clone_with(&self, cond: &str, p: impl IntoIterator<Item = SqlValue>) -> Self {
        self.clone().and(cond, p)
    }

    /// Append one more condition.
    pub fn and(mut self, cond: &str, p: impl IntoIterator<Item = SqlValue>) -> Self {
        if self.sql.is_empty() {
            self.sql = format!("WHERE {cond}");
        } else {
            self.sql = format!("{} AND {cond}", self.sql);
        }
        self.params.extend(p);
        self
    }
}

pub(crate) fn int(v: i64) -> SqlValue {
    SqlValue::Integer(v)
}

/// First local day of the bucket that contains `day`.
pub fn bucket_start(day: i64, g: Granularity, week_starts_monday: bool) -> i64 {
    match g {
        Granularity::Day => day,
        Granularity::Week => {
            // Day 0 (1970-01-01) was a Thursday: Monday-based weekday = (day + 3) mod 7.
            let dow_mon = (day + 3).rem_euclid(7);
            let back = if week_starts_monday {
                dow_mon
            } else {
                (dow_mon + 1) % 7
            };
            day - back
        }
        Granularity::Month => {
            let d = date_from_day(day);
            day_number(d.with_day(1).unwrap_or(d))
        }
    }
}

pub fn next_bucket(start: i64, g: Granularity) -> i64 {
    match g {
        Granularity::Day => start + 1,
        Granularity::Week => start + 7,
        Granularity::Month => {
            let d = date_from_day(start);
            let (y, m) = if d.month() == 12 {
                (d.year() + 1, 1)
            } else {
                (d.year(), d.month() + 1)
            };
            day_number(chrono::NaiveDate::from_ymd_opt(y, m, 1).unwrap_or(d))
        }
    }
}

/// Every bucket start between two days, inclusive.
pub fn bucket_range(from: i64, to: i64, g: Granularity, monday: bool) -> Vec<i64> {
    let mut out = Vec::new();
    let mut b = bucket_start(from, g, monday);
    while b <= to && out.len() < 5000 {
        out.push(b);
        b = next_bucket(b, g);
    }
    out
}

// ------------------------------------------------------------------------------- queries

pub fn totals(conn: &Connection, f: &Filters, mode: CostMode) -> Result<Totals> {
    let w = Where::new(f, false, true);
    let sql = format!(
        "SELECT {TOKEN_SUMS}, sum({}), sum(events), sum(unpriced_events) FROM {} {}",
        mode.col(),
        w.from,
        w.sql
    );
    Ok(conn.query_row(&sql, params_from_iter(w.params), |r| {
        Ok(Totals {
            tokens: TokenSums::from_row(r, 0)?,
            cost: r.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
            events: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
            unpriced_events: r.get::<_, Option<i64>>(7)?.unwrap_or(0),
        })
    })?)
}

pub fn facets(conn: &Connection) -> Result<Facets> {
    // One pass over the rollup, folded per dimension in memory.
    let mut st = conn.prepare(&format!(
        "SELECT source, model, project_name, machine, sum{TOTAL_EXPR}, sum(cost_api), sum(events), min(day), max(day)
         FROM daily_rollup GROUP BY source, model, project_name, machine"
    ))?;
    let mut maps: [HashMap<String, (i64, f64)>; 4] = Default::default();
    let (mut min_day, mut max_day, mut total_events): (Option<i64>, Option<i64>, i64) =
        (None, None, 0);
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let (tokens, cost): (i64, f64) = (r.get(4)?, r.get(5)?);
        for (i, m) in maps.iter_mut().enumerate() {
            let id: String = r.get(i)?;
            // Requests without a project folder (local models, imports) are no project choice.
            if i == 2 && id.is_empty() {
                continue;
            }
            let e = m.entry(id).or_default();
            e.0 += tokens;
            e.1 += cost;
        }
        total_events += r.get::<_, i64>(6)?;
        let (a, b): (i64, i64) = (r.get(7)?, r.get(8)?);
        min_day = Some(min_day.map_or(a, |x| x.min(a)));
        max_day = Some(max_day.map_or(b, |x| x.max(b)));
    }
    let [sources, models, projects, machines] = maps.map(|m| {
        let mut v: Vec<FacetItem> = m
            .into_iter()
            .map(|(id, (tokens, cost))| FacetItem { id, tokens, cost })
            .collect();
        v.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.id.cmp(&b.id)));
        v
    });
    Ok(Facets {
        sources,
        models,
        projects,
        machines,
        min_day,
        max_day,
        total_events,
    })
}

/// Per-day totals (tokens, cost) in a day range, gaps not filled.
pub(crate) fn daily(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
) -> Result<BTreeMap<i64, (TokenSums, f64)>> {
    let w = Where::new(f, false, true);
    let sql = format!(
        "SELECT day, {TOKEN_SUMS}, sum({}) FROM {} {} GROUP BY day",
        mode.col(),
        w.from,
        w.sql
    );
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(params_from_iter(w.params), |r| {
        Ok((
            r.get::<_, i64>(0)?,
            (TokenSums::from_row(r, 1)?, r.get::<_, f64>(6)?),
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TokenSeries {
    pub granularity: Granularity,
    /// Bucket start days.
    pub buckets: Vec<i64>,
    pub tokens: Vec<TokenSums>,
    pub cost: Vec<f64>,
}

/// Tokens split by bucket type, plus cost, per time bucket (gaps filled with zeros).
pub fn token_series(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    g: Granularity,
    cal: Calendar,
) -> Result<TokenSeries> {
    let days = daily(conn, f, mode)?;
    let from = f
        .from_day
        .or(days.keys().next().copied())
        .unwrap_or(cal.today);
    let to = f.to_day.unwrap_or(cal.today).max(from);
    let buckets = bucket_range(from, to, g, cal.week_starts_monday);
    let idx: HashMap<i64, usize> = buckets.iter().enumerate().map(|(i, b)| (*b, i)).collect();
    let mut tokens = vec![TokenSums::default(); buckets.len()];
    let mut cost = vec![0.0; buckets.len()];
    for (d, (t, c)) in days {
        if let Some(&i) = idx.get(&bucket_start(d, g, cal.week_starts_monday)) {
            tokens[i].add(&t);
            cost[i] += c;
        }
    }
    Ok(TokenSeries {
        granularity: g,
        buckets,
        tokens,
        cost,
    })
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SeriesLine {
    pub key: String,
    pub values: Vec<f64>,
    pub total: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SplitSeries {
    pub granularity: Granularity,
    pub dimension: Dimension,
    pub metric: Metric,
    pub buckets: Vec<i64>,
    /// Largest first; the rest folded into the key `__other`.
    pub lines: Vec<SeriesLine>,
}

fn metric_expr(m: Metric, mode: CostMode) -> String {
    match m {
        Metric::Tokens => format!("sum{TOTAL_EXPR}"),
        Metric::Cost => format!("sum({})", mode.col()),
        Metric::Events => "sum(events)".into(),
    }
}

/// One line per dimension value over time.
#[allow(clippy::too_many_arguments)]
pub fn split_series(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    g: Granularity,
    dim: Dimension,
    metric: Metric,
    top: usize,
    cal: Calendar,
) -> Result<SplitSeries> {
    let w = Where::new(f, false, true);
    let col = dim.rollup_col();
    let sql = format!(
        "SELECT day, {col}, {} FROM {} {} GROUP BY day, {col}",
        metric_expr(metric, mode),
        w.from,
        w.sql
    );
    let mut st = conn.prepare(&sql)?;
    let rows: Vec<(i64, String, f64)> = st
        .query_map(params_from_iter(w.params), |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, f64>(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let from = f
        .from_day
        .or(rows.iter().map(|r| r.0).min())
        .unwrap_or(cal.today);
    let to = f.to_day.unwrap_or(cal.today).max(from);
    let buckets = bucket_range(from, to, g, cal.week_starts_monday);
    let idx: HashMap<i64, usize> = buckets.iter().enumerate().map(|(i, b)| (*b, i)).collect();
    let mut by_key: HashMap<String, Vec<f64>> = HashMap::new();
    for (d, k, v) in rows {
        if let Some(&i) = idx.get(&bucket_start(d, g, cal.week_starts_monday)) {
            by_key.entry(k).or_insert_with(|| vec![0.0; buckets.len()])[i] += v;
        }
    }
    let mut lines: Vec<SeriesLine> = by_key
        .into_iter()
        .map(|(key, values)| {
            let total = values.iter().sum();
            SeriesLine { key, values, total }
        })
        .collect();
    lines.sort_by(|a, b| b.total.total_cmp(&a.total).then(a.key.cmp(&b.key)));
    if lines.len() > top.max(1) {
        let rest = lines.split_off(top.max(1));
        let mut values = vec![0.0; buckets.len()];
        for l in &rest {
            for (i, v) in l.values.iter().enumerate() {
                values[i] += v;
            }
        }
        let total = values.iter().sum();
        lines.push(SeriesLine {
            key: "__other".into(),
            values,
            total,
        });
    }
    Ok(SplitSeries {
        granularity: g,
        dimension: dim,
        metric,
        buckets,
        lines,
    })
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BreakdownRow {
    pub key: String,
    pub tokens: TokenSums,
    pub cost: f64,
    pub events: i64,
    pub sessions: i64,
    /// Share of total tokens, 0..1.
    pub share: f64,
    pub first_day: i64,
    pub last_day: i64,
}

/// Totals per dimension value, largest first.
pub fn breakdown(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    dim: Dimension,
) -> Result<Vec<BreakdownRow>> {
    let w = Where::new(f, false, true);
    let col = dim.rollup_col();
    let sql = format!(
        "SELECT {col}, {TOKEN_SUMS}, sum({}), sum(events), min(day), max(day) FROM {} {} GROUP BY {col}",
        mode.col(),
        w.from, w.sql
    );
    let mut st = conn.prepare(&sql)?;
    let mut rows: Vec<BreakdownRow> = st
        .query_map(params_from_iter(w.params), |r| {
            Ok(BreakdownRow {
                key: r.get(0)?,
                tokens: TokenSums::from_row(r, 1)?,
                cost: r.get(6)?,
                events: r.get(7)?,
                sessions: 0,
                share: 0.0,
                first_day: r.get(8)?,
                last_day: r.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    // Session counts from the session table.
    let ws = Where::new(f, true, true);
    let scol = dim.session_col();
    let mut st = conn.prepare(&format!(
        "SELECT {scol}, count(*) FROM session {} GROUP BY 1",
        ws.sql
    ))?;
    let counts: HashMap<String, i64> = st
        .query_map(params_from_iter(ws.params), |r| {
            Ok((
                r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                r.get(1)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let total: i64 = rows.iter().map(|r| r.tokens.total).sum();
    for r in &mut rows {
        r.sessions = counts.get(&r.key).copied().unwrap_or(0);
        r.share = if total > 0 {
            r.tokens.total as f64 / total as f64
        } else {
            0.0
        };
    }
    rows.sort_by(|a, b| b.tokens.total.cmp(&a.tokens.total).then(a.key.cmp(&b.key)));
    Ok(rows)
}

/// Sessions per dimension value (for the "by sessions" view of preferences).
pub fn session_counts(
    conn: &Connection,
    f: &Filters,
    dim: Dimension,
) -> Result<Vec<(String, i64)>> {
    let ws = Where::new(f, true, true);
    let mut st = conn.prepare(&format!(
        "SELECT {}, count(*) FROM session {} GROUP BY 1 ORDER BY 2 DESC",
        dim.session_col(),
        ws.sql
    ))?;
    let rows = st.query_map(params_from_iter(ws.params), |r| {
        Ok((
            r.get::<_, Option<String>>(0)?.unwrap_or_default(),
            r.get(1)?,
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

// ------------------------------------------------------------------------------- preferences

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Insight {
    /// `dominant_shift`: the leader changed; `rising`: biggest share gain; `steady`: one leader.
    pub kind: String,
    pub key: String,
    pub previous_key: Option<String>,
    pub from_bucket: i64,
    pub to_bucket: i64,
    /// Share of the period, 0..1.
    pub share: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Preferences {
    pub series: SplitSeries,
    pub insights: Vec<Insight>,
}

/// Monthly shares per tool or model, with one-line insights about who dominated.
pub fn preferences(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    dim: Dimension,
    metric: Metric,
    cal: Calendar,
) -> Result<Preferences> {
    let series = split_series(conn, f, mode, Granularity::Month, dim, metric, 7, cal)?;
    let n = series.buckets.len();
    let leader = |i: usize| -> Option<(&str, f64)> {
        let tot: f64 = series.lines.iter().map(|l| l.values[i]).sum();
        if tot <= 0.0 {
            return None;
        }
        series
            .lines
            .iter()
            .filter(|l| l.key != "__other")
            .max_by(|a, b| a.values[i].total_cmp(&b.values[i]))
            .map(|l| (l.key.as_str(), l.values[i] / tot))
    };
    let active: Vec<usize> = (0..n).filter(|&i| leader(i).is_some()).collect();
    let mut insights = Vec::new();
    if let (Some(&first), Some(&last)) = (active.first(), active.last()) {
        let (k0, _) = leader(first).unwrap();
        let (k1, s1) = leader(last).unwrap();
        if k0 != k1 {
            insights.push(Insight {
                kind: "dominant_shift".into(),
                key: k1.into(),
                previous_key: Some(k0.into()),
                from_bucket: series.buckets[first],
                to_bucket: series.buckets[last],
                share: s1,
            });
        } else {
            insights.push(Insight {
                kind: "steady".into(),
                key: k1.into(),
                previous_key: None,
                from_bucket: series.buckets[first],
                to_bucket: series.buckets[last],
                share: s1,
            });
        }
        if active.len() >= 2 {
            let prev = active[active.len() - 2];
            let share = |l: &SeriesLine, i: usize| {
                let tot: f64 = series.lines.iter().map(|x| x.values[i]).sum();
                if tot > 0.0 {
                    l.values[i] / tot
                } else {
                    0.0
                }
            };
            if let Some((l, gain)) = series
                .lines
                .iter()
                .filter(|l| l.key != "__other")
                .map(|l| (l, share(l, last) - share(l, prev)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
            {
                if gain > 0.05 && l.key != k1 {
                    insights.push(Insight {
                        kind: "rising".into(),
                        key: l.key.clone(),
                        previous_key: None,
                        from_bucket: series.buckets[prev],
                        to_bucket: series.buckets[last],
                        share: gain,
                    });
                }
            }
        }
    }
    Ok(Preferences { series, insights })
}

// ------------------------------------------------------------------------------- what if

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WhatIfRow {
    pub model: String,
    pub tokens: TokenSums,
    pub actual: f64,
    pub what_if: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WhatIf {
    pub target: String,
    /// Only this model was re-priced (the others keep their actual cost); `None` re-prices all.
    pub source: Option<String>,
    /// False when the target model has no price.
    pub priced: bool,
    pub actual: f64,
    pub what_if: f64,
    pub rows: Vec<WhatIfRow>,
}

/// Re-cost a selection as if every request had run on `target`, or with `source` only the
/// requests of that one model (the rest keep their actual cost). Uses token sums per model, so
/// long-context tiers are not applied.
pub fn what_if(
    conn: &Connection,
    f: &Filters,
    prices: &crate::pricing::PriceBook,
    target: &str,
    source: Option<&str>,
) -> Result<WhatIf> {
    let w = Where::new(f, false, true);
    let sql = format!(
        "SELECT model, sum(input), sum(output), sum(reasoning), sum(cache_read), sum(cache_write_5m), sum(cache_write_1h), sum(cost_api)
         FROM {} {} GROUP BY model ORDER BY sum{TOTAL_EXPR} DESC",
        w.from, w.sql
    );
    let resolved = prices.resolve(target);
    let price = resolved.as_ref().and_then(|r| prices.price_of(r)).cloned();
    let key = resolved
        .map(|r| r.key)
        .unwrap_or_else(|| target.to_string());
    let mut st = conn.prepare(&sql)?;
    let rows: Vec<WhatIfRow> = st
        .query_map(params_from_iter(w.params), |r| {
            let t = crate::model::Tokens {
                input: r.get(1)?,
                output: r.get(2)?,
                reasoning: r.get(3)?,
                cache_read: r.get(4)?,
                cache_write_5m: r.get(5)?,
                cache_write_1h: r.get(6)?,
            };
            let model: String = r.get(0)?;
            let actual: f64 = r.get(7)?;
            let what_if = if source.is_some_and(|s| s != model) {
                actual
            } else {
                price
                    .as_ref()
                    .map(|p| crate::pricing::cost(p, &key, &t, None))
                    .unwrap_or(0.0)
            };
            Ok(WhatIfRow {
                model,
                tokens: TokenSums {
                    input: t.input,
                    output: t.output,
                    reasoning: t.reasoning,
                    cache_read: t.cache_read,
                    cache_write: t.cache_write_5m + t.cache_write_1h,
                    total: t.total(),
                },
                actual,
                what_if,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(WhatIf {
        target: target.to_string(),
        source: source.map(str::to_string),
        priced: price.is_some(),
        actual: rows.iter().map(|r| r.actual).sum(),
        what_if: rows.iter().map(|r| r.what_if).sum(),
        rows,
    })
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UnpricedModel {
    pub model: String,
    pub sources: Vec<String>,
    pub events: i64,
    pub tokens: i64,
}

/// Models without a price, largest first.
pub fn unpriced(conn: &Connection) -> Result<Vec<UnpricedModel>> {
    let mut st = conn.prepare(&format!(
        "SELECT model_raw, group_concat(DISTINCT source), count(*), sum{TOTAL_EXPR}
         FROM usage_event WHERE price_source = 'unknown' GROUP BY model_raw ORDER BY 4 DESC"
    ))?;
    let rows = st.query_map([], |r| {
        Ok(UnpricedModel {
            model: r.get(0)?,
            sources: r
                .get::<_, String>(1)?
                .split(',')
                .map(str::to_string)
                .collect(),
            events: r.get(2)?,
            tokens: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
