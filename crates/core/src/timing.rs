//! Time spent around the AI: who waits for whom (12), model speed by day (13) and the best
//! time to start heavy work (14). See docs/time-and-pace.md.
//!
//! Waiting comes from the times of the user's prompts (session marks of kind `prompt`, written
//! by the Claude Code and Codex parsers) and of the responses; speed from `request_timing`.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use rusqlite::{params, params_from_iter, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::query::{Filters, Where};
use crate::tz::Bucketer;

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;

/// A gap longer than this is a pause, not waiting: it is left out of both sides.
pub const LONG_PAUSE: i64 = 30 * MIN;
/// A permission prompt counts at most this long.
const MAX_PERMISSION_WAIT: i64 = 30 * MIN;
/// Tools whose logs hold prompt times.
pub const WITH_PROMPTS: [&str; 2] = ["claude_code", "codex"];

// ----------------------------------------------------------------------------- 12. waiting

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WaitDay {
    pub day: i64,
    /// The AI working while you wait: from a prompt to the last response of its turn.
    pub ai_ms: i64,
    /// The AI waiting for you: from the end of a turn to your next prompt, plus permission
    /// prompts.
    pub user_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WaitProject {
    pub project: String,
    pub ai_ms: i64,
    pub user_ms: i64,
    pub turns: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Waiting {
    pub ai_ms: i64,
    pub user_ms: i64,
    /// Part of `user_ms` spent on permission prompts.
    pub permission_ms: i64,
    pub turns: i64,
    /// Median length of a turn and of your reply time.
    pub median_turn_ms: i64,
    pub median_reply_ms: i64,
    /// Gaps over 30 minutes, left out.
    pub pauses: i64,
    pub days: Vec<WaitDay>,
    pub projects: Vec<WaitProject>,
    /// Tools in the period whose logs have no prompt times.
    pub silent: Vec<String>,
}

/// One session's timeline: prompt times, response times and permission waits (ts, ms).
#[derive(Debug, Default, Clone)]
pub struct Timeline {
    pub prompts: Vec<i64>,
    pub responses: Vec<i64>,
    pub permissions: Vec<(i64, i64)>,
}

/// One turn: when it started, how long the AI worked, how long you then took to reply
/// (`None` for the last turn or after a long pause) and the permission waits inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    pub start: i64,
    pub ai_ms: i64,
    pub reply_ms: Option<i64>,
    pub permission_ms: i64,
    /// Long gaps left out of this turn and the reply after it.
    pub pauses: i64,
}

/// Split a session into turns. Within a turn, gaps between consecutive responses longer than
/// [`LONG_PAUSE`] are left out; permission waits move from the AI's side to yours.
pub fn turns(t: &Timeline) -> Vec<Turn> {
    let mut prompts = t.prompts.clone();
    prompts.sort_unstable();
    prompts.dedup();
    let mut responses = t.responses.clone();
    responses.sort_unstable();
    let mut out = Vec::new();
    for (i, &p) in prompts.iter().enumerate() {
        let next = prompts.get(i + 1).copied().unwrap_or(i64::MAX);
        let inside: Vec<i64> = responses
            .iter()
            .copied()
            .filter(|&r| r >= p && r < next)
            .collect();
        let Some(&end) = inside.last() else { continue };
        let mut pauses = 0;
        let mut ai = 0;
        let mut prev = p;
        for &r in &inside {
            let gap = r - prev;
            if gap > LONG_PAUSE {
                pauses += 1;
            } else {
                ai += gap;
            }
            prev = r;
        }
        let permission: i64 = t
            .permissions
            .iter()
            .filter(|(at, _)| *at >= p && *at <= end)
            .map(|(_, ms)| (*ms).clamp(0, MAX_PERMISSION_WAIT))
            .sum::<i64>()
            .min(ai);
        let reply = (next != i64::MAX).then(|| next - end);
        let reply_ms = match reply {
            Some(r) if r > LONG_PAUSE => {
                pauses += 1;
                None
            }
            r => r,
        };
        out.push(Turn {
            start: p,
            ai_ms: ai - permission,
            reply_ms,
            permission_ms: permission,
            pauses,
        });
    }
    out
}

fn median(v: &mut [i64]) -> i64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[v.len() / 2]
}

type Key = (String, String);

pub fn waiting(conn: &Connection, f: &Filters, b: &Bucketer) -> Result<Waiting> {
    // Sessions in the filter, with their project.
    let w = Where::new(f, true, true);
    let mut st = conn.prepare(&format!(
        "SELECT source, session_id, COALESCE(project_name, ''), start_ts FROM session {}",
        w.sql
    ))?;
    let mut q = st.query(params_from_iter(w.params.iter()))?;
    let mut sessions: HashMap<Key, String> = HashMap::new();
    let mut from = i64::MAX;
    let mut tools: Vec<String> = Vec::new();
    while let Some(r) = q.next()? {
        let key: Key = (r.get(0)?, r.get(1)?);
        from = from.min(r.get::<_, i64>(3)?);
        if !tools.contains(&key.0) {
            tools.push(key.0.clone());
        }
        sessions.insert(key, r.get(2)?);
    }
    let mut out = Waiting::default();
    tools.sort();
    out.silent = tools
        .into_iter()
        .filter(|t| !WITH_PROMPTS.contains(&t.as_str()))
        .collect();
    if sessions.is_empty() {
        return Ok(out);
    }
    let mut lines: HashMap<Key, Timeline> = HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT source, session_id, kind, ts, detail FROM session_mark
             WHERE ts >= ?1 AND kind IN ('prompt', 'permission') AND agent = ''",
        )?;
        let mut q = st.query([from])?;
        let mut asked: Vec<(Key, i64, String)> = Vec::new();
        while let Some(r) = q.next()? {
            let key: Key = (r.get(0)?, r.get(1)?);
            if !sessions.contains_key(&key) {
                continue;
            }
            let kind: String = r.get(2)?;
            let ts: i64 = r.get(3)?;
            if kind == "prompt" {
                lines.entry(key).or_default().prompts.push(ts);
            } else {
                asked.push((key, ts, r.get(4)?));
            }
        }
        // Permission waits: from the call to the answer.
        let mut call = conn.prepare_cached(
            "SELECT e.ts FROM tool_call c JOIN usage_event e ON e.dedup_key = c.event_key
             WHERE c.source = ?1 AND c.call_id = ?2",
        )?;
        for (key, at, id) in asked {
            if !lines.contains_key(&key) {
                continue;
            }
            let start: Option<i64> = call.query_row(params![key.0, id], |r| r.get(0)).ok();
            if let Some(s) = start {
                lines.get_mut(&key).unwrap().permissions.push((at, at - s));
            }
        }
    }
    {
        let mut st = conn.prepare(
            "SELECT source, session_id, ts FROM usage_event
             WHERE ts >= ?1 AND is_subagent = 0 AND session_id IS NOT NULL",
        )?;
        let mut q = st.query([from])?;
        while let Some(r) = q.next()? {
            let key: Key = (r.get(0)?, r.get(1)?);
            if let Some(t) = lines.get_mut(&key) {
                t.responses.push(r.get(2)?);
            }
        }
    }
    let mut days: BTreeMap<i64, WaitDay> = BTreeMap::new();
    let mut projects: HashMap<String, WaitProject> = HashMap::new();
    let (mut turn_ms, mut reply_ms) = (Vec::new(), Vec::new());
    for (key, line) in &lines {
        let project = sessions.get(key).cloned().unwrap_or_default();
        for t in turns(line) {
            let (day, _, _) = b.bucket(t.start);
            if f.from_day.is_some_and(|d| day < d) || f.to_day.is_some_and(|d| day > d) {
                continue;
            }
            let user = t.reply_ms.unwrap_or(0) + t.permission_ms;
            out.ai_ms += t.ai_ms;
            out.user_ms += user;
            out.permission_ms += t.permission_ms;
            out.turns += 1;
            out.pauses += t.pauses;
            turn_ms.push(t.ai_ms);
            if let Some(r) = t.reply_ms {
                reply_ms.push(r);
            }
            let d = days.entry(day).or_insert(WaitDay {
                day,
                ..Default::default()
            });
            d.ai_ms += t.ai_ms;
            d.user_ms += user;
            let p = projects
                .entry(project.clone())
                .or_insert_with(|| WaitProject {
                    project: project.clone(),
                    ..Default::default()
                });
            p.ai_ms += t.ai_ms;
            p.user_ms += user;
            p.turns += 1;
        }
    }
    out.median_turn_ms = median(&mut turn_ms);
    out.median_reply_ms = median(&mut reply_ms);
    out.days = days.into_values().collect();
    let mut projects: Vec<WaitProject> = projects.into_values().collect();
    projects.sort_by_key(|p| (std::cmp::Reverse(p.ai_ms + p.user_ms), p.project.clone()));
    projects.truncate(12);
    out.projects = projects;
    Ok(out)
}

// ------------------------------------------------------------------------ 13. speed by day

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SpeedDay {
    pub day: i64,
    pub requests: i64,
    pub median_first_ms: i64,
    pub tokens_per_sec: Option<f64>,
    /// Much slower than the model's usual: first token 1.5× later, or 1.5× fewer tokens per
    /// second.
    pub slow: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SpeedSeries {
    pub model: String,
    pub source: String,
    pub requests: i64,
    pub median_first_ms: i64,
    pub tokens_per_sec: Option<f64>,
    pub days: Vec<SpeedDay>,
}

/// Slower than usual by this factor.
pub const SLOW_FACTOR: f64 = 1.5;
/// A day needs this many timed requests of a model to be judged.
const MIN_DAY_REQUESTS: i64 = 3;

/// Per model: (first-token ms, output tokens, answer ms) of each timed request by day.
type DayTimes = BTreeMap<i64, (Vec<i64>, i64, i64)>;

/// Whether a day is slow against the model's usual first-token time and speed.
pub fn is_slow(
    day_first: i64,
    day_tps: Option<f64>,
    usual_first: i64,
    usual_tps: Option<f64>,
) -> bool {
    let late = usual_first > 0
        && day_first as f64 >= usual_first as f64 * SLOW_FACTOR
        && day_first - usual_first >= 1_000;
    let sluggish = match (day_tps, usual_tps) {
        (Some(d), Some(u)) if u > 0.0 => d * SLOW_FACTOR <= u,
        _ => false,
    };
    late || sluggish
}

pub fn speed_days(conn: &Connection, f: &Filters, b: &Bucketer) -> Result<Vec<SpeedSeries>> {
    let w = crate::query::event_where_as(f, "e");
    let sql = format!(
        "SELECT e.model, e.source, e.ts, t.first_ms, t.last_ms, e.output + e.reasoning
         FROM request_timing t JOIN usage_event e ON e.dedup_key = t.event_key {}",
        w.sql
    );
    let mut st = conn.prepare(&sql)?;
    let mut q = st.query(params_from_iter(w.params.iter()))?;
    let mut by: HashMap<Key, DayTimes> = HashMap::new();
    while let Some(r) = q.next()? {
        let (first, last): (i64, i64) = (r.get(3)?, r.get(4)?);
        if first < 0 || last < first || last > crate::agents::MAX_ANSWER_MS {
            continue;
        }
        let (day, _, _) = b.bucket(r.get(2)?);
        let e = by
            .entry((r.get(0)?, r.get(1)?))
            .or_default()
            .entry(day)
            .or_default();
        e.0.push(first);
        if last - first >= 500 || last >= 1000 {
            e.1 += r.get::<_, i64>(5)?;
            e.2 += last;
        }
    }
    let tps = |toks: i64, ms: i64| (ms > 0).then_some(toks as f64 / (ms as f64 / 1000.0));
    let mut out: Vec<SpeedSeries> = by
        .into_iter()
        .map(|((model, source), days)| {
            let mut all: Vec<i64> = days.values().flat_map(|d| d.0.iter().copied()).collect();
            let toks: i64 = days.values().map(|d| d.1).sum();
            let ms: i64 = days.values().map(|d| d.2).sum();
            let usual_first = median(&mut all);
            let usual_tps = tps(toks, ms);
            let days = days
                .into_iter()
                .map(|(day, (mut firsts, toks, ms))| {
                    let requests = firsts.len() as i64;
                    let first = median(&mut firsts);
                    let speed = tps(toks, ms);
                    SpeedDay {
                        day,
                        requests,
                        median_first_ms: first,
                        tokens_per_sec: speed,
                        slow: requests >= MIN_DAY_REQUESTS
                            && is_slow(first, speed, usual_first, usual_tps),
                    }
                })
                .collect::<Vec<_>>();
            SpeedSeries {
                requests: days.iter().map(|d| d.requests).sum(),
                model,
                source,
                median_first_ms: usual_first,
                tokens_per_sec: usual_tps,
                days,
            }
        })
        .filter(|s| s.requests >= 10)
        .collect();
    out.sort_by_key(|s| (std::cmp::Reverse(s.requests), s.model.clone()));
    out.truncate(6);
    Ok(out)
}

// ------------------------------------------------------------------ 14. best time to start

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StartCell {
    /// 0–100: higher is a better time to start heavy work.
    pub score: f64,
    /// Share of a fresh 5-hour window you usually have at this hour (1 = nothing used in the
    /// 5 hours before).
    pub room: f64,
    /// First-token time here against your usual (1 = usual or faster; `None`: too few requests).
    pub speed: Option<f64>,
    /// Overload and rate-limit errors per 100 requests.
    pub errors: Option<f64>,
    /// Share of the weeks you worked at this hour.
    pub usual: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StartPick {
    pub dow: i64,
    pub hour: i64,
    pub score: f64,
    /// `fresh` (a new 5-hour window), `fast` (answers faster than usual), `calm` (few overloads).
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BestStart {
    /// `cells[weekday 0=Mon][hour]`.
    pub cells: Vec<Vec<StartCell>>,
    /// The best three times among the hours you usually work.
    pub picks: Vec<StartPick>,
    pub weeks: f64,
}

/// Weights of the score: room in the 5-hour window, speed, few errors.
const W_ROOM: f64 = 0.6;
const W_SPEED: f64 = 0.25;
const W_ERRORS: f64 = 0.15;
/// A slot needs this many timed requests for its speed to count.
const MIN_SLOT_REQUESTS: usize = 5;

/// Score of one slot. `speed`/`errors` of `None` count as neutral.
pub fn start_score(room: f64, speed: Option<f64>, errors: Option<f64>) -> f64 {
    let s = speed.unwrap_or(1.0).clamp(0.0, 1.0);
    let e = 1.0 - (errors.unwrap_or(0.0) / 10.0).clamp(0.0, 1.0);
    ((W_ROOM * room.clamp(0.0, 1.0) + W_SPEED * s + W_ERRORS * e) * 100.0).round()
}

/// From the last `weeks_back` weeks of usage (global filters for tools and projects): how
/// much of the 5-hour window is usually used already at each hour, how fast answers come and
/// how often the service is overloaded.
pub fn best_start(conn: &Connection, f: &Filters, b: &Bucketer, now: i64) -> Result<BestStart> {
    const WEEKS: i64 = 8;
    let from = now - WEEKS * 7 * DAY;
    let mut g = f.clone();
    g.from_day = None;
    g.to_day = None;
    let w = Where::new(&g, false, false);
    let and = if w.sql.is_empty() {
        "WHERE".to_string()
    } else {
        format!("{} AND", w.sql)
    };
    // Cost per hour bucket (UTC hours since epoch).
    let mut st = conn.prepare(&format!(
        "SELECT ts / 3600000, sum(COALESCE(cost_api, cost_reported, 0)) FROM usage_event {and} ts >= ? AND ts <= ?
         GROUP BY ts / 3600000"
    ))?;
    let mut ps = w.params.clone();
    ps.push(rusqlite::types::Value::Integer(from));
    ps.push(rusqlite::types::Value::Integer(now));
    let hours: HashMap<i64, f64> = st
        .query_map(params_from_iter(ps.iter()), |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let first = hours.keys().min().copied();
    let mut out = BestStart {
        cells: vec![vec![StartCell::default(); 24]; 7],
        ..Default::default()
    };
    let Some(first) = first else { return Ok(out) };
    let span_hours = now / HOUR - first + 1;
    out.weeks = span_hours as f64 / (7 * 24) as f64;
    // For each hour since the first: spend in the 5 hours before, and whether you worked.
    let mut before: Vec<Vec<Vec<f64>>> = vec![vec![Vec::new(); 24]; 7];
    let mut worked = vec![vec![0usize; 24]; 7];
    let mut seen = vec![vec![0usize; 24]; 7];
    for h in first..=now / HOUR {
        let (_, hour, dow) = b.bucket(h * HOUR);
        let (d, hr) = (dow as usize, hour as usize);
        let prev: f64 = (1..=5)
            .map(|k| hours.get(&(h - k)).copied().unwrap_or(0.0))
            .sum();
        before[d][hr].push(prev);
        seen[d][hr] += 1;
        if hours.get(&h).copied().unwrap_or(0.0) > 0.0 {
            worked[d][hr] += 1;
        }
    }
    // What a full window usually costs you: the 95th percentile of 5-hour spends.
    let mut spends: Vec<f64> = before
        .iter()
        .flatten()
        .flatten()
        .copied()
        .filter(|v| *v > 0.0)
        .collect();
    spends.sort_by(f64::total_cmp);
    let cap = spends
        .get(((spends.len() as f64) * 0.95) as usize)
        .or(spends.last())
        .copied()
        .unwrap_or(0.0);
    // Speed and errors by slot (tools with timings only).
    let mut firsts: Vec<Vec<Vec<i64>>> = vec![vec![Vec::new(); 24]; 7];
    let mut all_first = Vec::new();
    {
        let mut st = conn.prepare(&format!(
            "SELECT e.ts, t.first_ms FROM request_timing t
             JOIN usage_event e ON e.dedup_key = t.event_key {and} e.ts >= ? AND e.ts <= ?"
        ))?;
        let mut q = st.query(params_from_iter(ps.iter()))?;
        while let Some(r) = q.next()? {
            let first: i64 = r.get(1)?;
            if !(0..=crate::agents::MAX_ANSWER_MS).contains(&first) {
                continue;
            }
            let (_, hour, dow) = b.bucket(r.get(0)?);
            firsts[dow as usize][hour as usize].push(first);
            all_first.push(first);
        }
    }
    let usual_first = median(&mut all_first);
    let mut requests = vec![vec![0i64; 24]; 7];
    let mut errors = vec![vec![0i64; 24]; 7];
    {
        let mut st = conn.prepare(&format!(
            "SELECT ts FROM usage_event {and} ts >= ? AND ts <= ?"
        ))?;
        let mut q = st.query(params_from_iter(ps.iter()))?;
        while let Some(r) = q.next()? {
            let (_, hour, dow) = b.bucket(r.get(0)?);
            requests[dow as usize][hour as usize] += 1;
        }
        let tools = &f.sources;
        let mut st = conn.prepare(
            "SELECT source, ts FROM api_error WHERE ts >= ?1 AND ts <= ?2
             AND kind IN ('overloaded', 'rate_limit')",
        )?;
        let mut q = st.query(params![from, now])?;
        while let Some(r) = q.next()? {
            let source: String = r.get(0)?;
            if !tools.is_empty() && !tools.contains(&source) {
                continue;
            }
            let (_, hour, dow) = b.bucket(r.get(1)?);
            errors[dow as usize][hour as usize] += 1;
        }
    }
    let mut candidates = Vec::new();
    for d in 0..7 {
        for h in 0..24 {
            let used = &before[d][h];
            let avg = if used.is_empty() {
                0.0
            } else {
                used.iter().sum::<f64>() / used.len() as f64
            };
            let room = if cap > 0.0 {
                (1.0 - avg / cap).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let speed = (firsts[d][h].len() >= MIN_SLOT_REQUESTS && usual_first > 0).then(|| {
                let m = median(&mut firsts[d][h]);
                (usual_first as f64 / m.max(1) as f64).min(1.0)
            });
            let errs =
                (requests[d][h] >= 20).then(|| errors[d][h] as f64 * 100.0 / requests[d][h] as f64);
            let usual = if seen[d][h] > 0 {
                worked[d][h] as f64 / seen[d][h] as f64
            } else {
                0.0
            };
            let score = start_score(room, speed, errs);
            out.cells[d][h] = StartCell {
                score,
                room,
                speed,
                errors: errs,
                usual,
            };
            candidates.push((d, h));
        }
    }
    // Picks: hours you work in at least a quarter of the weeks; else every hour you ever worked.
    let pool: Vec<(usize, usize)> = {
        let usual: Vec<_> = candidates
            .iter()
            .copied()
            .filter(|&(d, h)| out.cells[d][h].usual >= 0.25)
            .collect();
        if usual.len() >= 3 {
            usual
        } else {
            candidates
                .into_iter()
                .filter(|&(d, h)| out.cells[d][h].usual > 0.0)
                .collect()
        }
    };
    let mut pool = pool;
    pool.sort_by(|a, b| {
        out.cells[b.0][b.1]
            .score
            .total_cmp(&out.cells[a.0][a.1].score)
            .then(a.cmp(b))
    });
    for (d, h) in pool.into_iter().take(3) {
        let c = &out.cells[d][h];
        let mut reasons = Vec::new();
        if c.room >= 0.8 {
            reasons.push("fresh".to_string());
        }
        if c.speed.is_some_and(|s| s >= 0.95) {
            reasons.push("fast".to_string());
        }
        if c.errors.is_some_and(|e| e < 1.0) {
            reasons.push("calm".to_string());
        }
        out.picks.push(StartPick {
            dow: d as i64,
            hour: h as i64,
            score: c.score,
            reasons,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
