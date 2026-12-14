//! F23: days whose spend is far above the usual level, with the session, project or model that
//! made the difference.
//!
//! Baseline = median spend of the same weekday over the previous 8 weeks; spread = MAD. A day
//! is flagged when its spend is at least 3× the baseline, clearly outside the usual spread and
//! above a minimum. Nothing is flagged with less than 14 days of history.

use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::forecast::{daily_values, first_day};
use crate::query::CostMode;

pub const MIN_HISTORY_DAYS: i64 = 14;
pub const RATIO: f64 = 3.0;
const WEEKS: i64 = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionRef {
    pub source: String,
    pub session_id: String,
    pub project: Option<String>,
    /// First and last request of the session on that day (UTC ms).
    pub start_ts: i64,
    pub end_ts: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Cause {
    /// `session`, `project` or `model`.
    pub kind: String,
    /// Share of the day's spend (0..1).
    pub share: f64,
    /// Project name or model id (for a session: its project).
    pub label: Option<String>,
    pub session: Option<SessionRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Anomaly {
    pub day: i64,
    /// `None` = all tools together.
    pub tool: Option<String>,
    pub spend: f64,
    pub baseline: f64,
    /// spend / baseline (∞ is reported as spend / 0.01).
    pub ratio: f64,
    /// Today, still in progress.
    pub live: bool,
    pub cause: Option<Cause>,
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// Is `spend` an anomaly against same-weekday history `same_dow`? Returns `(baseline, ratio)`.
pub fn check(same_dow: &[f64], spend: f64, min_spend: f64) -> Option<(f64, f64)> {
    if same_dow.is_empty() || spend < min_spend {
        return None;
    }
    let mut v = same_dow.to_vec();
    let base = median(&mut v);
    let mut dev: Vec<f64> = same_dow.iter().map(|x| (x - base).abs()).collect();
    let mad = median(&mut dev) * 1.4826;
    let ratio = spend / base.max(0.01);
    (spend >= RATIO * base && spend >= base + 3.0 * mad).then_some((base, ratio))
}

/// Anomalies for days `from..=to` (`to` may be today: `live`), for all tools and for each tool.
/// Dismissed days are left out.
pub fn detect(
    conn: &Connection,
    mode: CostMode,
    today: i64,
    from: i64,
    to: i64,
    min_spend: f64,
) -> Result<Vec<Anomaly>> {
    let dismissed = dismissed(conn)?;
    let mut tools: Vec<Option<String>> = vec![None];
    let mut st =
        conn.prepare("SELECT DISTINCT source FROM daily_rollup WHERE day BETWEEN ?1 AND ?2")?;
    for s in st.query_map(params![from, to], |r| r.get::<_, String>(0))? {
        tools.push(Some(s?));
    }
    let mut out = Vec::new();
    for tool in &tools {
        let Some(first) = first_day(conn, tool.as_deref())? else {
            continue;
        };
        let start = (from - WEEKS * 7).max(first);
        if start > to {
            continue;
        }
        let values = daily_values(conn, mode, start, to, tool.as_deref())?;
        let at = |d: i64| values.get((d - start) as usize).map(|v| v.cost);
        for day in from.max(first + MIN_HISTORY_DAYS)..=to {
            let key = (day, tool.clone().unwrap_or_default());
            if dismissed.contains(&key) {
                continue;
            }
            let Some(spend) = at(day) else { continue };
            let same: Vec<f64> = (1..=WEEKS)
                .map(|w| day - 7 * w)
                .filter(|d| *d >= first)
                .filter_map(at)
                .collect();
            if let Some((baseline, ratio)) = check(&same, spend, min_spend) {
                out.push(Anomaly {
                    day,
                    tool: tool.clone(),
                    spend,
                    baseline,
                    ratio,
                    live: day == today,
                    cause: explain(conn, mode, day, tool.as_deref())?,
                });
            }
        }
    }
    out.sort_by(|a, b| b.day.cmp(&a.day).then(a.tool.cmp(&b.tool)));
    Ok(out)
}

fn cost_expr(mode: CostMode) -> &'static str {
    match mode {
        CostMode::Api => "coalesce(cost_api, 0)",
        CostMode::Reported => "coalesce(cost_reported, 0)",
        CostMode::Best => "coalesce(cost_reported, cost_api, 0)",
    }
}

/// What made the day expensive: one session (≥ 40% of the spend), else a project (≥ 50%),
/// else the top model.
pub fn explain(
    conn: &Connection,
    mode: CostMode,
    day: i64,
    tool: Option<&str>,
) -> Result<Option<Cause>> {
    let c = cost_expr(mode);
    let total: f64 = conn.query_row(
        &format!("SELECT coalesce(sum({c}),0) FROM usage_event WHERE day = ?1 AND (?2 IS NULL OR source = ?2)"),
        params![day, tool],
        |r| r.get(0),
    )?;
    if total <= 0.0 {
        return Ok(None);
    }
    let top_session = conn
        .query_row(
            &format!(
                "SELECT source, session_id, max(project_name), min(ts), max(ts), sum({c}) AS s
                 FROM usage_event WHERE day = ?1 AND (?2 IS NULL OR source = ?2) AND session_id IS NOT NULL
                 GROUP BY source, session_id ORDER BY s DESC LIMIT 1"
            ),
            params![day, tool],
            |r| {
                Ok((
                    SessionRef {
                        source: r.get(0)?,
                        session_id: r.get(1)?,
                        project: r.get(2)?,
                        start_ts: r.get(3)?,
                        end_ts: r.get(4)?,
                    },
                    r.get::<_, f64>(5)?,
                ))
            },
        )
        .ok();
    if let Some((s, v)) = top_session {
        if v / total >= 0.4 {
            return Ok(Some(Cause {
                kind: "session".into(),
                share: v / total,
                label: s.project.clone(),
                session: Some(s),
            }));
        }
    }
    let top = |col: &str| -> Option<(String, f64)> {
        conn.query_row(
            &format!(
                "SELECT {col}, sum({c}) AS s FROM usage_event
                 WHERE day = ?1 AND (?2 IS NULL OR source = ?2) AND {col} IS NOT NULL
                 GROUP BY {col} ORDER BY s DESC LIMIT 1"
            ),
            params![day, tool],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()
    };
    if let Some((p, v)) = top("project_name") {
        if v / total >= 0.5 {
            return Ok(Some(Cause {
                kind: "project".into(),
                share: v / total,
                label: Some(p),
                session: None,
            }));
        }
    }
    Ok(top("model").map(|(m, v)| Cause {
        kind: "model".into(),
        share: v / total,
        label: Some(m),
        session: None,
    }))
}

fn dismissed(conn: &Connection) -> Result<HashSet<(i64, String)>> {
    let mut st = conn.prepare("SELECT day, tool FROM anomaly_dismissed")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Mark an anomaly as expected: it is no longer shown, marked or notified.
pub fn dismiss(conn: &Connection, day: i64, tool: Option<&str>, now: i64) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO anomaly_dismissed(day, tool, dismissed_at) VALUES(?1, ?2, ?3)",
        params![day, tool.unwrap_or(""), now],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::model::{Tokens, UsageEvent};

    #[test]
    fn rule() {
        // Normal week: nothing.
        assert!(check(&[10.0, 12.0, 9.0, 11.0], 14.0, 5.0).is_none());
        // One spike.
        let (b, r) = check(&[10.0, 12.0, 9.0, 11.0], 45.0, 5.0).unwrap();
        assert_eq!(b, 10.5);
        assert!((r - 45.0 / 10.5).abs() < 1e-9);
        // Below the minimum.
        assert!(check(&[0.5, 0.4], 3.0, 5.0).is_none());
        // Noisy history: 3× the median but inside the usual spread.
        assert!(check(&[1.0, 10.0, 1.0, 10.0, 1.0, 10.0, 1.0, 9.0], 18.0, 5.0).is_none());
    }

    fn ev(day: i64, session: &str, project: &str, cost: f64, n: usize) -> UsageEvent {
        let mut e = UsageEvent::new(
            "claude_code",
            format!("{day}-{session}-{n}"),
            "claude-sonnet-4-5",
            day * 86_400_000 + 10 * 3_600_000 + n as i64 * 60_000,
        );
        e.session_id = Some(session.into());
        e.project_path = Some(format!("/home/demo/{project}"));
        e.tokens = Tokens {
            input: 1000,
            output: 100,
            ..Default::default()
        };
        e.cost_reported = Some(cost);
        e
    }

    fn db_with(days: &[(i64, f64)], spike_day: i64) -> Db {
        let mut evs = Vec::new();
        for &(d, c) in days {
            evs.push(ev(d, &format!("s{d}"), "project-a", c, 0));
        }
        // On the spike day one long session in project-b makes most of the spend.
        for n in 0..10 {
            evs.push(ev(spike_day, "big", "project-b", 4.0, n + 1));
        }
        crate::testutil::db_with(&evs, "UTC")
    }

    #[test]
    fn spike_is_explained_by_its_session() {
        let days: Vec<(i64, f64)> = (20000..20060).map(|d| (d, 10.0)).collect();
        let db = db_with(&days, 20059);
        let a = detect(&db.conn, CostMode::Reported, 20059, 20000, 20059, 5.0).unwrap();
        let all: Vec<_> = a.iter().filter(|x| x.tool.is_none()).collect();
        assert_eq!(all.len(), 1, "{a:?}");
        let x = all[0];
        assert_eq!(x.day, 20059);
        assert!(x.live);
        assert!((x.ratio - 5.0).abs() < 1e-9);
        let cause = x.cause.as_ref().unwrap();
        assert_eq!(cause.kind, "session");
        assert_eq!(cause.session.as_ref().unwrap().session_id, "big");
        assert_eq!(cause.label.as_deref(), Some("project-b"));
        assert!((cause.share - 0.8).abs() < 1e-9);
        // Per tool too (only one tool here).
        assert!(a.iter().any(|x| x.tool.as_deref() == Some("claude_code")));
        dismiss(&db.conn, 20059, None, 0).unwrap();
        let a = detect(&db.conn, CostMode::Reported, 20059, 20000, 20059, 5.0).unwrap();
        assert!(a.iter().all(|x| x.tool.is_some()));
    }

    #[test]
    fn slow_rise_and_short_history_are_not_flagged() {
        let rise: Vec<(i64, f64)> = (20000..20084)
            .map(|d| (d, 5.0 + (d - 20000) as f64 * 0.5))
            .collect();
        let db = db_with(&rise, 30000);
        let a = detect(&db.conn, CostMode::Reported, 20083, 20000, 20083, 5.0).unwrap();
        assert!(a.is_empty(), "{a:?}");
        let short: Vec<(i64, f64)> = (20000..20010).map(|d| (d, 1.0)).collect();
        let db = db_with(&short, 20012);
        let a = detect(&db.conn, CostMode::Reported, 20012, 20000, 20012, 5.0).unwrap();
        assert!(a.is_empty(), "{a:?}");
    }
}
