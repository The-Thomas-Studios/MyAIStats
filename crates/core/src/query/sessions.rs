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
}

pub(crate) const SESSION_COLS: &str = "source, session_id, machine, project_name, project_path, main_model, start_ts, end_ts, duration_ms, active_ms, events, input, output, reasoning, cache_read, cache_write_5m + cache_write_1h, cost_api, cost_reported, cost_best, has_subagents";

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
    /// Matches project, model or session id.
    pub search: Option<String>,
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
    if let Some(s) = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let like = format!("%{}%", s.replace('%', "\\%").replace('_', "\\_"));
        w = w.and(
            "(project_name LIKE ? ESCAPE '\\' OR main_model LIKE ? ESCAPE '\\' OR session_id LIKE ? ESCAPE '\\' OR project_path LIKE ? ESCAPE '\\')",
            std::iter::repeat_n(SqlValue::Text(like), 4),
        );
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
    Ok(Some(SessionDetail {
        session,
        events,
        truncated,
        models,
    }))
}
