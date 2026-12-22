//! Claude Code sessions that run in Anthropic's cloud (claude.ai/code, sessions started from
//! GitHub or the Claude app). They leave no logs on this computer, so their totals come from the
//! sessions API that Claude Code itself uses (see `net::claude_cloud_sessions`). That list also
//! holds Remote Control sessions, which run on a person's own computer: their logs are counted
//! there, so they are left out here.
//!
//! The API gives one running total per session (tokens by kind and cost), not per request. Each
//! session is stored as rows per local day under source `claude_code`, machine `cloud`, with the
//! dedup key `cloud:<session>:<day>`:
//! - a session seen for the first time has its total spread evenly over the days it ran;
//! - later, whatever the total grew by is added to the day of the session's last activity.
//!
//! Only numbers, the model id, the repository and timestamps are read; titles and transcripts
//! never are.

use std::collections::HashMap;

use rusqlite::{params, Connection};
use serde_json::Value;

use crate::model::{Tokens, UsageEvent};
use crate::tz::Bucketer;

/// Machine name of cloud rows (the Sessions screen shows it).
pub const MACHINE: &str = "cloud";
/// Dedup key prefix of cloud rows.
pub const KEY_PREFIX: &str = "cloud:";

#[derive(Debug, Clone, PartialEq)]
pub struct CloudSession {
    pub id: String,
    pub created_ms: i64,
    pub updated_ms: i64,
    pub model: String,
    /// `github.com/owner/repo` when the session works on a repository.
    pub repo: Option<String>,
    pub tokens: Tokens,
    pub cost: f64,
}

fn num(v: Option<&Value>) -> i64 {
    v.and_then(|x| {
        x.as_i64()
            .or_else(|| x.as_f64().map(|f| f as i64))
            .or_else(|| x.as_str()?.parse().ok())
    })
    .unwrap_or(0)
    .max(0)
}

fn ts(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::String(s) => chrono::DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|d| d.timestamp_millis()),
        Value::Number(n) => n.as_f64().and_then(crate::util::epoch_to_ms),
        _ => None,
    }
}

/// `https://github.com/Owner/Repo(.git)` → `github.com/Owner/Repo`.
fn repo_of(url: &str) -> Option<String> {
    let s = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let s = s.split_once("://").map_or(s, |(_, r)| r);
    let s = s
        .rsplit_once('@')
        .map_or(s, |(_, r)| r)
        .replacen(':', "/", 1);
    (s.matches('/').count() >= 2).then_some(s)
}

/// The session's id. The current list names a session `cse_…`, the older one `session_…`; the
/// rest is the same, and the older form is the one stored.
pub fn session_id(v: &Value) -> Option<String> {
    let id = v.get("id")?.as_str()?;
    Some(match id.strip_prefix("cse_") {
        Some(rest) => format!("session_{rest}"),
        None => id.to_string(),
    })
}

/// A Remote Control session: it runs on a person's own computer, not in the cloud.
pub fn is_remote_control(v: &Value) -> bool {
    v.get("environment_kind").and_then(Value::as_str) == Some("bridge")
}

/// The running totals: `external_metadata.usage` (as the API serves it), with lenient fallbacks
/// in case the nesting changes.
fn usage_of(v: &Value) -> Option<&Value> {
    ["/external_metadata/usage", "/metadata/usage", "/usage"]
        .iter()
        .find_map(|p| v.pointer(p))
        .filter(|u| u.is_object())
}

pub fn has_usage(v: &Value) -> bool {
    usage_of(v).is_some()
}

/// One session object of the sessions API; `None` for a Remote Control session, or without an id
/// or any usage.
pub fn parse_session(v: &Value) -> Option<CloudSession> {
    if is_remote_control(v) {
        return None;
    }
    let id = session_id(v)?;
    let usage = usage_of(v)?;
    let tokens = Tokens {
        input: num(usage.get("input_tokens")),
        output: num(usage.get("output_tokens")),
        cache_read: num(usage
            .get("cache_read_tokens")
            .or(usage.get("cache_read_input_tokens"))),
        cache_write_5m: num(usage
            .get("cache_write_tokens")
            .or(usage.get("cache_creation_input_tokens"))),
        ..Tokens::default()
    };
    let cost = usage
        .get("cost_usd")
        .and_then(Value::as_f64)
        .filter(|c| c.is_finite() && *c >= 0.0)
        .unwrap_or(0.0);
    if tokens.total() == 0 && cost == 0.0 {
        return None;
    }
    let created_ms = ts(v.get("created_at"))?;
    let updated_ms = ts(v.get("updated_at").or(v.get("last_event_at")))
        .unwrap_or(created_ms)
        .max(created_ms);
    // The older list has `session_context`, the current one `config`.
    let model = [
        "/session_context/model",
        "/config/model",
        "/external_metadata/model",
    ]
    .iter()
    .find_map(|p| v.pointer(p)?.as_str().filter(|m| !m.is_empty()))
    .unwrap_or("claude")
    .to_string();
    let repo = ["/session_context/sources", "/config/sources"]
        .iter()
        .find_map(|p| {
            v.pointer(p)?.as_array()?.iter().find_map(|s| {
                s.pointer("/git_repository/url")
                    .or(s.get("url"))
                    .and_then(Value::as_str)
                    .and_then(repo_of)
            })
        })
        .or_else(|| {
            // `{"owner/repo": "branch"}`
            let repos = v
                .pointer("/external_metadata/current_branches")?
                .as_object()?;
            let name = repos.keys().find(|k| k.matches('/').count() == 1)?;
            Some(format!("github.com/{name}"))
        });
    Some(CloudSession {
        id,
        created_ms,
        updated_ms,
        model,
        repo,
        tokens,
        cost,
    })
}

/// Every session with usage in a list response (`data` array, or a bare array).
pub fn parse_list(v: &Value) -> Vec<CloudSession> {
    let items = v
        .get("data")
        .or(v.get("sessions"))
        .and_then(Value::as_array)
        .or(v.as_array());
    items
        .map(|a| a.iter().filter_map(parse_session).collect())
        .unwrap_or_default()
}

/// Delete what earlier versions stored for Remote Control sessions (they were counted twice: here
/// and from the logs of the computer they ran on). Returns the sessions and days to rebuild.
pub fn forget(conn: &Connection, ids: &[String]) -> rusqlite::Result<crate::db::Dirty> {
    let mut dirty = crate::db::Dirty::default();
    for id in ids {
        let mut st = conn.prepare_cached(
            "SELECT DISTINCT day FROM usage_event
             WHERE source = 'claude_code' AND session_id = ?1 AND dedup_key LIKE 'cloud:%'",
        )?;
        let days = st
            .query_map([id], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if days.is_empty() {
            continue;
        }
        conn.execute(
            "DELETE FROM usage_event
             WHERE source = 'claude_code' AND session_id = ?1 AND dedup_key LIKE 'cloud:%'",
            [id],
        )?;
        dirty.days.extend(days);
        dirty
            .sessions
            .insert((crate::sources::claude_code::ID.to_string(), id.clone()));
    }
    Ok(dirty)
}

/// What is stored for one cloud session and day.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DayRow {
    pub tokens: Tokens,
    pub cost: f64,
}

/// Stored cloud rows by session id and day.
pub fn stored(conn: &Connection) -> rusqlite::Result<HashMap<String, HashMap<i64, DayRow>>> {
    let mut st = conn.prepare(
        "SELECT session_id, day, input, output, cache_read, cache_write_5m, COALESCE(cost_reported, 0)
         FROM usage_event WHERE source = 'claude_code' AND dedup_key LIKE 'cloud:%'",
    )?;
    let mut out: HashMap<String, HashMap<i64, DayRow>> = HashMap::new();
    let rows = st.query_map(params![], |r| {
        Ok((
            r.get::<_, Option<String>>(0)?,
            r.get::<_, i64>(1)?,
            DayRow {
                tokens: Tokens {
                    input: r.get(2)?,
                    output: r.get(3)?,
                    cache_read: r.get(4)?,
                    cache_write_5m: r.get(5)?,
                    ..Tokens::default()
                },
                cost: r.get(6)?,
            },
        ))
    })?;
    for r in rows {
        let (sid, day, row) = r?;
        if let Some(sid) = sid {
            out.entry(sid).or_default().insert(day, row);
        }
    }
    Ok(out)
}

fn sub(a: &Tokens, b: &Tokens) -> Tokens {
    Tokens {
        input: (a.input - b.input).max(0),
        output: (a.output - b.output).max(0),
        cache_read: (a.cache_read - b.cache_read).max(0),
        cache_write_5m: (a.cache_write_5m - b.cache_write_5m).max(0),
        ..Tokens::default()
    }
}

fn add(a: &Tokens, b: &Tokens) -> Tokens {
    Tokens {
        input: a.input + b.input,
        output: a.output + b.output,
        cache_read: a.cache_read + b.cache_read,
        cache_write_5m: a.cache_write_5m + b.cache_write_5m,
        ..Tokens::default()
    }
}

/// Split `t` into `n` near-equal parts (the remainder goes to the last part).
fn split(t: &Tokens, n: i64, k: i64) -> Tokens {
    let part = |v: i64| v / n + if k == n - 1 { v % n } else { 0 };
    Tokens {
        input: part(t.input),
        output: part(t.output),
        cache_read: part(t.cache_read),
        cache_write_5m: part(t.cache_write_5m),
        ..Tokens::default()
    }
}

fn event(s: &CloudSession, day: i64, ts: i64, row: &DayRow) -> UsageEvent {
    let mut e = UsageEvent::new(
        crate::sources::claude_code::ID,
        format!("{KEY_PREFIX}{}:{day}", s.id),
        s.model.clone(),
        ts,
    );
    e.session_id = Some(s.id.clone());
    e.project_path = s.repo.clone();
    e.tokens = row.tokens;
    // Without a reported cost the row is priced like any other usage.
    e.cost_reported = (row.cost > 0.0).then_some(row.cost);
    e.quality = 10;
    e.replace = true;
    e
}

/// Most days one session is spread over (longer ones put the rest on the last day).
const MAX_SPREAD_DAYS: i64 = 60;

/// Rows to write so the stored days add up to each session's current total.
pub fn plan(
    sessions: &[CloudSession],
    stored: &HashMap<String, HashMap<i64, DayRow>>,
    b: &Bucketer,
) -> Vec<UsageEvent> {
    let mut out = Vec::new();
    for s in sessions {
        let last_day = b.bucket(s.updated_ms).0;
        match stored.get(&s.id).filter(|d| !d.is_empty()) {
            None => {
                // First sight: spread the total over the days the session ran.
                let first_day = b.bucket(s.created_ms).0.max(last_day - MAX_SPREAD_DAYS + 1);
                let n = last_day - first_day + 1;
                for (k, day) in (first_day..=last_day).enumerate() {
                    let k = k as i64;
                    let cost = if k == n - 1 {
                        s.cost - (s.cost / n as f64) * (n - 1) as f64
                    } else {
                        s.cost / n as f64
                    };
                    let row = DayRow {
                        tokens: split(&s.tokens, n, k),
                        cost,
                    };
                    let start = b.day_start_ms(day);
                    let ts = (start + 12 * 3_600_000).clamp(s.created_ms, s.updated_ms.max(start));
                    out.push(event(s, day, ts.max(start), &row));
                }
            }
            Some(days) => {
                let mut sum = DayRow::default();
                for r in days.values() {
                    sum.tokens = add(&sum.tokens, &r.tokens);
                    sum.cost += r.cost;
                }
                let grew = sub(&s.tokens, &sum.tokens);
                let more_cost = (s.cost - sum.cost).max(0.0);
                if grew.total() == 0 && more_cost < 1e-9 {
                    continue;
                }
                let base = days.get(&last_day).cloned().unwrap_or_default();
                let row = DayRow {
                    tokens: add(&base.tokens, &grew),
                    cost: base.cost + more_cost,
                };
                out.push(event(s, last_day, s.updated_ms, &row));
            }
        }
    }
    out
}

// ------------------------------------------------------------------------ Codex cloud tasks

/// Tool id of Codex cloud tasks in `cloud_task`.
pub const CODEX_TASKS: &str = "codex";

/// One Codex cloud task: only its id, times and a short status word are kept.
#[derive(Debug, Clone, PartialEq)]
pub struct CloudTask {
    pub id: String,
    pub created_ms: i64,
    pub updated_ms: Option<i64>,
    pub status: Option<String>,
}

/// A short status word (`completed`, `failed`…), never free text.
fn status_word(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?.trim().to_ascii_lowercase();
    (!s.is_empty()
        && s.len() <= 32
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c == '_' || c == '-'))
    .then_some(s)
}

/// One page of the Codex task list: the tasks and the cursor of the next page. The format is
/// undocumented, so several spellings are accepted; an item without an id or a creation time is
/// skipped. Titles and prompts are never read.
pub fn parse_codex_tasks(v: &Value) -> (Vec<CloudTask>, Option<String>) {
    let items = ["items", "tasks", "data", "results"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_array))
        .or(v.as_array());
    let tasks = items
        .map(|a| {
            a.iter()
                .filter_map(|t| {
                    let id = t.get("id").or(t.get("task_id"))?.as_str()?.to_string();
                    let created_ms = ts(t.get("created_at").or(t.get("created")))?;
                    let updated_ms = ts(t.get("updated_at").or(t.get("updated")));
                    let status = status_word(
                        t.pointer("/task_status_display/latest_turn_status_display/turn_status")
                            .or(t.pointer("/task_status_display/state"))
                            .or(t.get("status"))
                            .or(t.get("state")),
                    );
                    Some(CloudTask {
                        id,
                        created_ms,
                        updated_ms,
                        status,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let cursor = ["cursor", "next_cursor", "next"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str))
        .filter(|c| !c.is_empty())
        .map(str::to_string);
    (tasks, cursor)
}

/// Store tasks (new ones are added, known ones get their latest status). Returns how many were
/// new.
pub fn store_tasks(conn: &Connection, tool: &str, tasks: &[CloudTask]) -> rusqlite::Result<usize> {
    let mut known = conn.prepare_cached("SELECT 1 FROM cloud_task WHERE tool = ?1 AND id = ?2")?;
    let mut up = conn.prepare_cached(
        "INSERT INTO cloud_task(tool, id, created_ms, updated_ms, status) VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(tool, id) DO UPDATE SET
            updated_ms = COALESCE(excluded.updated_ms, updated_ms),
            status = COALESCE(excluded.status, status)",
    )?;
    let mut new = 0;
    for t in tasks {
        if !known.exists(params![tool, t.id])? {
            new += 1;
        }
        up.execute(params![tool, t.id, t.created_ms, t.updated_ms, t.status])?;
    }
    Ok(new)
}

/// Task counts: all, created since local midnight 6 and 29 days ago (7 and 30 days with today),
/// and by status.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct TaskCounts {
    pub total: i64,
    pub last7: i64,
    pub last30: i64,
    pub failed: i64,
}

pub fn task_counts(
    conn: &Connection,
    tool: &str,
    now_ms: i64,
    b: &Bucketer,
) -> rusqlite::Result<TaskCounts> {
    let today = b.today(now_ms);
    let from7 = b.day_start_ms(today - 6);
    let from30 = b.day_start_ms(today - 29);
    conn.query_row(
        "SELECT COUNT(*),
                COALESCE(SUM(created_ms >= ?2), 0),
                COALESCE(SUM(created_ms >= ?3), 0),
                COALESCE(SUM(status IN ('failed', 'error', 'errored', 'cancelled')), 0)
         FROM cloud_task WHERE tool = ?1",
        params![tool, from7, from30],
        |r| {
            Ok(TaskCounts {
                total: r.get(0)?,
                last7: r.get(1)?,
                last30: r.get(2)?,
                failed: r.get(3)?,
            })
        },
    )
}

#[cfg(test)]
mod tests;
