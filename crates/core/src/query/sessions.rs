//! Sessions list and session detail.

use anyhow::Result;
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CostMode, Filters, TokenSums, Where};

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionRow {
    pub source: String,
    pub session_id: String,
    pub machine: String,
    pub project: Option<String>,
    pub project_path: Option<String>,
    pub model: Option<String>,
    pub start_ts: i64,
    pub end_ts: i64,
    pub duration_ms: i64,
    pub active_ms: i64,
    pub events: i64,
    pub tokens: TokenSums,
    pub cost: f64,
    pub has_subagents: bool,
    /// Tag ids on the session.
    pub tags: Vec<i64>,
}

pub(crate) const SESSION_COLS: &str = "source, session_id, machine, project_name, project_path, main_model, start_ts, end_ts, duration_ms, active_ms, events, input, output, reasoning, cache_read, cache_write_5m + cache_write_1h, cost_api, cost_reported, cost_best, has_subagents,
    (SELECT group_concat(st.tag_id) FROM session_tag st WHERE st.source = session.source AND st.session_id = session.session_id)";

pub(crate) fn session_row(r: &rusqlite::Row, mode: CostMode) -> rusqlite::Result<SessionRow> {
    let tokens = TokenSums::from_row(r, 11)?;
    let cost = match mode {
        CostMode::Api => r.get(16)?,
        CostMode::Reported => r.get(17)?,
        CostMode::Best => r.get(18)?,
    };
    Ok(SessionRow {
        source: r.get(0)?,
        session_id: r.get(1)?,
        machine: r.get(2)?,
        project: r.get(3)?,
        project_path: r.get(4)?,
        model: r.get(5)?,
        start_ts: r.get(6)?,
        end_ts: r.get(7)?,
        duration_ms: r.get(8)?,
        active_ms: r.get(9)?,
        events: r.get(10)?,
        tokens,
        cost,
        has_subagents: r.get(19)?,
        tags: r
            .get::<_, Option<String>>(20)?
            .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
            .unwrap_or_default(),
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SessionSort {
    #[default]
    Start,
    Duration,
    Tokens,
    Cost,
    Events,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export, optional_fields)]
pub struct SessionQuery {
    pub sort: SessionSort,
    pub ascending: bool,
    pub offset: i64,
    pub limit: i64,
    /// Full-text search over tool, project, path, model, machine, tags, note, commit subjects
    /// and session id (word prefixes, all words must match).
    pub search: Option<String>,
    /// Cost range in USD (in the current cost mode).
    pub min_cost: Option<f64>,
    pub max_cost: Option<f64>,
    /// Active-time range in milliseconds.
    pub min_duration_ms: Option<i64>,
    pub max_duration_ms: Option<i64>,
}

/// FTS5 query from free text: every word becomes a quoted prefix term; `None` without words.
pub fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{}\"*", w.to_lowercase()))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionPage {
    pub total: i64,
    pub rows: Vec<SessionRow>,
}

pub fn sessions(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    q: &SessionQuery,
) -> Result<SessionPage> {
    let mut w = Where::new(f, true, true);
    if let Some(m) = q.search.as_deref().and_then(fts_query) {
        w = w.and(
            "(source, session_id) IN (SELECT k.source, k.session_id FROM session_fts
                JOIN session_key k ON k.id = session_fts.rowid WHERE session_fts MATCH ?)",
            [SqlValue::Text(m)],
        );
    }
    let col = mode.col();
    if let Some(v) = q.min_cost.filter(|v| v.is_finite()) {
        w = w.and(&format!("{col} >= ?"), [SqlValue::Real(v)]);
    }
    if let Some(v) = q.max_cost.filter(|v| v.is_finite()) {
        w = w.and(&format!("{col} <= ?"), [SqlValue::Real(v)]);
    }
    if let Some(v) = q.min_duration_ms {
        w = w.and("active_ms >= ?", [SqlValue::Integer(v)]);
    }
    if let Some(v) = q.max_duration_ms {
        w = w.and("active_ms <= ?", [SqlValue::Integer(v)]);
    }
    let total: i64 = conn.query_row(
        &format!("SELECT count(*) FROM session {}", w.sql),
        params_from_iter(w.params.clone()),
        |r| r.get(0),
    )?;
    let order = match q.sort {
        SessionSort::Start => "start_ts",
        SessionSort::Duration => "active_ms",
        SessionSort::Tokens => "total_tokens",
        SessionSort::Cost => mode.col(),
        SessionSort::Events => "events",
    };
    let dir = if q.ascending { "ASC" } else { "DESC" };
    let limit = if q.limit <= 0 { 200 } else { q.limit.min(2000) };
    let mut p = w.params;
    p.push(SqlValue::Integer(limit));
    p.push(SqlValue::Integer(q.offset.max(0)));
    let mut st = conn.prepare(&format!(
        "SELECT {SESSION_COLS} FROM session {} ORDER BY {order} {dir}, start_ts DESC LIMIT ? OFFSET ?",
        w.sql
    ))?;
    let rows = st
        .query_map(params_from_iter(p), |r| session_row(r, mode))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(SessionPage { total, rows })
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EventPoint {
    pub ts: i64,
    pub model: String,
    pub tokens: TokenSums,
    pub cost: f64,
    pub is_subagent: bool,
    pub is_fast: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModelShare {
    pub model: String,
    pub tokens: i64,
    pub cost: f64,
    pub events: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionDetail {
    pub session: SessionRow,
    /// Requests in time order (at most 5,000; `truncated` says when more exist).
    pub events: Vec<EventPoint>,
    pub truncated: bool,
    pub models: Vec<ModelShare>,
    /// Spend per minute over all requests. Idle stretches up to `MINUTE_GAP` minutes are filled
    /// with zero minutes; longer ones are collapsed and reported in `gap_before`.
    pub minutes: Vec<MinuteSpend>,
}

/// Idle minutes kept on the per-minute chart before a gap is collapsed.
pub const MINUTE_GAP: i64 = 5;

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MinuteSpend {
    /// Start of the minute, UTC ms.
    pub ts: i64,
    pub tokens: i64,
    pub cost: f64,
    /// Idle minutes collapsed right before this one (0 = contiguous).
    pub gap_before: i64,
}

/// Group (minute, tokens, cost) rows into the chart series: short idle runs become zero
/// minutes, long ones are collapsed.
pub fn collapse_minutes(rows: &[(i64, i64, f64)]) -> Vec<MinuteSpend> {
    let mut out: Vec<MinuteSpend> = Vec::with_capacity(rows.len());
    let mut prev: Option<i64> = None;
    for &(m, tokens, cost) in rows {
        let mut gap_before = 0;
        if let Some(p) = prev {
            let idle = m - p - 1;
            if idle > MINUTE_GAP {
                gap_before = idle;
            } else {
                for z in p + 1..m {
                    out.push(MinuteSpend {
                        ts: z * 60_000,
                        tokens: 0,
                        cost: 0.0,
                        gap_before: 0,
                    });
                }
            }
        }
        out.push(MinuteSpend {
            ts: m * 60_000,
            tokens,
            cost,
            gap_before,
        });
        prev = Some(m);
    }
    out
}

pub fn session_detail(
    conn: &Connection,
    source: &str,
    session_id: &str,
    mode: CostMode,
) -> Result<Option<SessionDetail>> {
    let Ok(session) = conn.query_row(
        &format!("SELECT {SESSION_COLS} FROM session WHERE source = ?1 AND session_id = ?2"),
        params![source, session_id],
        |r| session_row(r, mode),
    ) else {
        return Ok(None);
    };
    let cost = match mode {
        CostMode::Api => "COALESCE(cost_api, 0)",
        CostMode::Reported => "COALESCE(cost_reported, 0)",
        CostMode::Best => "COALESCE(cost_reported, cost_api, 0)",
    };
    let mut st = conn.prepare(&format!(
        "SELECT ts, model, input, output, reasoning, cache_read, cache_write_5m + cache_write_1h, {cost}, is_subagent, is_fast
         FROM usage_event WHERE source = ?1 AND session_id = ?2 ORDER BY ts LIMIT 5001"
    ))?;
    let mut events: Vec<EventPoint> = st
        .query_map(params![source, session_id], |r| {
            Ok(EventPoint {
                ts: r.get(0)?,
                model: r.get(1)?,
                tokens: TokenSums::from_row(r, 2)?,
                cost: r.get(7)?,
                is_subagent: r.get(8)?,
                is_fast: r.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let truncated = events.len() > 5000;
    events.truncate(5000);
    let mut st = conn.prepare(&format!(
        "SELECT model, sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h), sum({cost}), count(*)
         FROM usage_event WHERE source = ?1 AND session_id = ?2 GROUP BY model ORDER BY 2 DESC"
    ))?;
    let models = st
        .query_map(params![source, session_id], |r| {
            Ok(ModelShare {
                model: r.get(0)?,
                tokens: r.get(1)?,
                cost: r.get(2)?,
                events: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = conn.prepare(&format!(
        "SELECT ts / 60000, sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h), sum({cost})
         FROM usage_event WHERE source = ?1 AND session_id = ?2 GROUP BY 1 ORDER BY 1"
    ))?;
    let rows: Vec<(i64, i64, f64)> = st
        .query_map(params![source, session_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Some(SessionDetail {
        session,
        events,
        truncated,
        models,
        minutes: collapse_minutes(&rows),
    }))
}
