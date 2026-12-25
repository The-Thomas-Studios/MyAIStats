//! F10: sessions whose context has grown too large.
//!
//! The prompt of each request is input + cache read + cache writes. A session is flagged when a
//! prompt passes a share of the model's context window (default 60%), or when the cost per
//! request has grown at least 3× since the first five requests while output per request stayed
//! small (the context is what costs money, not the answers).
//!
//! Advice uses only commands the tool really has: `/compact` exists in Claude Code and Codex CLI;
//! every other tool gets "start a new session".

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::pricing::PriceBook;

pub const GROWTH: f64 = 3.0;
const EDGE: usize = 5;
/// Output per request counts as "small" below this many tokens even if it grew.
const SMALL_OUTPUT: f64 = 2_000.0;

/// One request of a session, in time order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Request {
    pub ts: i64,
    pub prompt: f64,
    pub output: f64,
    pub cost: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextPoint {
    pub ts: i64,
    pub prompt: f64,
    /// Share of the context window in percent, when the window is known.
    pub pct: Option<f64>,
    pub cost: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextReport {
    pub source: String,
    pub session_id: String,
    pub model: Option<String>,
    pub window: Option<i64>,
    pub peak_pct: Option<f64>,
    pub flagged: bool,
    /// `context` (window share) or `cost_growth`.
    pub reason: Option<String>,
    /// Cost per request: last five / first five.
    pub growth: Option<f64>,
    /// `compact` (the tool's `/compact` command) or `new_session`.
    pub advice: String,
    /// When the session first crossed the line (UTC ms).
    pub flagged_at: Option<i64>,
    pub points: Vec<ContextPoint>,
}

pub fn advice(source: &str) -> &'static str {
    match source {
        "claude_code" | "codex" => "compact",
        _ => "new_session",
    }
}

/// Decide for one session. Returns `(flagged, reason, peak_pct, growth, flagged_at)`.
pub fn analyze(
    reqs: &[Request],
    window: Option<i64>,
    threshold_pct: f64,
) -> (
    bool,
    Option<&'static str>,
    Option<f64>,
    Option<f64>,
    Option<i64>,
) {
    let window = window.filter(|w| *w > 0).map(|w| w as f64);
    let mut peak = None::<f64>;
    let mut at = None;
    if let Some(w) = window {
        for r in reqs {
            let pct = r.prompt / w * 100.0;
            peak = Some(peak.map_or(pct, |p: f64| p.max(pct)));
            if at.is_none() && pct >= threshold_pct {
                at = Some(r.ts);
            }
        }
    }
    if let Some(ts) = at {
        return (true, Some("context"), peak, growth(reqs), Some(ts));
    }
    let g = growth(reqs);
    if let Some(g) = g {
        let n = reqs.len();
        let out = |s: &[Request]| s.iter().map(|r| r.output).sum::<f64>() / s.len() as f64;
        let (o0, o1) = (out(&reqs[..EDGE]), out(&reqs[n - EDGE..]));
        if g >= GROWTH && o1 <= (1.5 * o0).max(SMALL_OUTPUT) {
            // The first request whose cost passed 3× the early average.
            let c0 = reqs[..EDGE].iter().map(|r| r.cost).sum::<f64>() / EDGE as f64;
            let ts = reqs.iter().find(|r| r.cost >= GROWTH * c0).map(|r| r.ts);
            return (true, Some("cost_growth"), peak, Some(g), ts);
        }
    }
    (false, None, peak, g, None)
}

fn growth(reqs: &[Request]) -> Option<f64> {
    let n = reqs.len();
    if n < 2 * EDGE {
        return None;
    }
    let avg = |s: &[Request]| s.iter().map(|r| r.cost).sum::<f64>() / s.len() as f64;
    let (c0, c1) = (avg(&reqs[..EDGE]), avg(&reqs[n - EDGE..]));
    (c0 > 0.0).then_some(c1 / c0)
}

fn requests(
    conn: &Connection,
    source: &str,
    session: &str,
) -> Result<(Vec<Request>, Option<String>)> {
    let mut st = conn.prepare_cached(
        "SELECT ts, input + cache_read + cache_write_5m + cache_write_1h, output + reasoning,
                coalesce(cost_api, cost_reported, 0), model
         FROM usage_event WHERE source = ?1 AND session_id = ?2 AND is_subagent = 0 ORDER BY ts",
    )?;
    let mut models: HashMap<String, usize> = HashMap::new();
    let rows = st.query_map(params![source, session], |r| {
        Ok((
            Request {
                ts: r.get(0)?,
                prompt: r.get::<_, i64>(1)? as f64,
                output: r.get::<_, i64>(2)? as f64,
                cost: r.get(3)?,
            },
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (req, m) = row?;
        *models.entry(m).or_default() += 1;
        out.push(req);
    }
    let model = models.into_iter().max_by_key(|(_, n)| *n).map(|(m, _)| m);
    Ok((out, model))
}

/// Context window of `model`: user override, else the price catalog.
pub fn window_of(prices: &PriceBook, overrides: &HashMap<String, i64>, model: &str) -> Option<i64> {
    overrides
        .get(model)
        .copied()
        .or_else(|| prices.context_window(model))
}

pub fn session_report(
    conn: &Connection,
    prices: &PriceBook,
    overrides: &HashMap<String, i64>,
    source: &str,
    session: &str,
    threshold_pct: f64,
) -> Result<ContextReport> {
    let (reqs, model) = requests(conn, source, session)?;
    let window = model
        .as_deref()
        .and_then(|m| window_of(prices, overrides, m));
    let (flagged, reason, peak, growth, at) = analyze(&reqs, window, threshold_pct);
    Ok(ContextReport {
        source: source.into(),
        session_id: session.into(),
        model,
        window,
        peak_pct: peak,
        flagged,
        reason: reason.map(str::to_string),
        growth,
        advice: advice(source).into(),
        flagged_at: at,
        points: reqs
            .iter()
            .map(|r| ContextPoint {
                ts: r.ts,
                prompt: r.prompt,
                pct: window.map(|w| r.prompt / w as f64 * 100.0),
                cost: r.cost,
            })
            .collect(),
    })
}

/// Flagged sessions among those active since `since_ms` (for notifications and the
/// status-line helper). Points are left out.
pub fn recent_flags(
    conn: &Connection,
    prices: &PriceBook,
    overrides: &HashMap<String, i64>,
    since_ms: i64,
    threshold_pct: f64,
) -> Result<Vec<ContextReport>> {
    let mut st = conn.prepare(
        "SELECT source, session_id FROM session WHERE end_ts >= ?1 ORDER BY end_ts DESC LIMIT 200",
    )?;
    let ids: Vec<(String, String)> = st
        .query_map([since_ms], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    for (src, sid) in ids {
        let mut r = session_report(conn, prices, overrides, &src, &sid, threshold_pct)?;
        if r.flagged {
            r.points.clear();
            out.push(r);
        }
    }
    Ok(out)
}

/// `{"<session id>": {"pct": 72, "advice": "compact"}}` for the status-line helper.
pub fn flags_json(flags: &[ContextReport]) -> serde_json::Value {
    let mut m = serde_json::Map::new();
    for f in flags {
        m.insert(
            f.session_id.clone(),
            serde_json::json!({ "pct": f.peak_pct.unwrap_or(0.0).round(), "advice": f.advice }),
        );
    }
    serde_json::Value::Object(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Tokens, UsageEvent};

    fn reqs(prompts: &[f64], outputs: f64, cost_per_k: f64) -> Vec<Request> {
        prompts
            .iter()
            .enumerate()
            .map(|(i, p)| Request {
                ts: i as i64 * 60_000,
                prompt: *p,
                output: outputs,
                cost: p / 1000.0 * cost_per_k,
            })
            .collect()
    }

    #[test]
    fn window_share_flags_once() {
        let r = reqs(
            &[20_000.0, 60_000.0, 110_000.0, 125_000.0, 150_000.0],
            500.0,
            0.003,
        );
        let (f, why, peak, _, at) = analyze(&r, Some(200_000), 60.0);
        assert!(f);
        assert_eq!(why, Some("context"));
        assert_eq!(peak, Some(75.0));
        assert_eq!(at, Some(3 * 60_000)); // 125k = 62.5% is the first crossing
        let (f, ..) = analyze(&r, Some(400_000), 60.0);
        assert!(!f);
    }

    #[test]
    fn cost_growth_with_small_output() {
        let mut p: Vec<f64> = (0..12).map(|i| 10_000.0 + i as f64 * 10_000.0).collect();
        let r = reqs(&p, 300.0, 0.003);
        let (f, why, _, g, _) = analyze(&r, None, 60.0);
        assert!(f, "growth {g:?}");
        assert_eq!(why, Some("cost_growth"));
        // Big answers explain the cost: not flagged.
        let mut r2 = reqs(&p, 300.0, 0.003);
        for x in r2.iter_mut().skip(7) {
            x.output = 20_000.0;
        }
        assert!(!analyze(&r2, None, 60.0).0);
        // Too few requests to judge growth.
        p.truncate(8);
        assert!(!analyze(&reqs(&p, 300.0, 0.003), None, 60.0).0);
    }

    #[test]
    fn fixture_session_is_flagged_with_advice() {
        let mut evs = Vec::new();
        for i in 0..8 {
            let mut e = UsageEvent::new(
                "claude_code",
                format!("k{i}"),
                "claude-sonnet-4-5",
                1_700_000_000_000 + i * 60_000,
            );
            e.session_id = Some("grow".into());
            e.tokens = Tokens {
                input: 50,
                cache_read: 20_000 * (i + 1),
                output: 400,
                ..Default::default()
            };
            evs.push(e);
        }
        let mut other = UsageEvent::new("gemini", "g1", "gemini-2.5-pro", 1_700_000_000_000);
        other.session_id = Some("small".into());
        other.tokens.input = 1000;
        evs.push(other);
        let db = crate::testutil::db_with(&evs, "UTC");
        let mut ov = HashMap::new();
        ov.insert("claude-sonnet-4-5".to_string(), 200_000);
        let flags = recent_flags(&db.conn, &PriceBook::empty(), &ov, 0, 60.0).unwrap();
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].session_id, "grow");
        assert_eq!(flags[0].advice, "compact");
        assert_eq!(flags[0].flagged_at, Some(1_700_000_000_000 + 5 * 60_000));
        let j = flags_json(&flags);
        assert_eq!(j["grow"]["pct"], 80.0);
        assert_eq!(advice("gemini"), "new_session");
    }
}
