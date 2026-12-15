//! Estimated Claude plan windows (the fallback when neither the status-line helper nor the
//! Anthropic opt-in gave a real number).
//!
//! 5-hour windows are rebuilt the way ccusage does it: a window starts at the first request after
//! the previous window ended, floored to the hour, and lasts 5 hours. Usage is measured in
//! API-equivalent USD, which follows Anthropic's weighting of cached tokens better than raw
//! token counts. The ceiling of a window comes, in order of preference, from the user's manual
//! calibration, from real observations (status line, Anthropic endpoint, "usage limit reached"
//! lines in transcripts: usage at that moment ÷ reported percent), or from a rough default for the
//! chosen plan. Without a plan and without observations nothing is estimated.

use anyhow::Result;
use rusqlite::{params, Connection};

use crate::model::LimitSnapshot;

const HOUR: i64 = 3_600_000;
pub const BLOCK: i64 = 5 * HOUR;
pub const WEEK: i64 = 7 * 24 * HOUR;

/// Rough API-equivalent USD a window holds per plan: `(5 h, weekly)`. Anthropic publishes no
/// token numbers; these only bootstrap the estimate until a real observation calibrates it.
pub fn plan_default(plan: &str) -> Option<(f64, f64)> {
    match plan {
        "pro" => Some((6.0, 60.0)),
        "max5" => Some((30.0, 300.0)),
        "max20" => Some((120.0, 1200.0)),
        _ => None,
    }
}

/// Start of every 5-hour window touched by `ts` (sorted ascending).
pub fn blocks(ts: &[i64]) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::new();
    for &t in ts {
        match out.last() {
            Some(&s) if t < s + BLOCK => {}
            _ => out.push(t - t.rem_euclid(HOUR)),
        }
    }
    out
}

/// The window containing `t`, if any request fell in one.
pub fn block_of(starts: &[i64], t: i64) -> Option<i64> {
    let i = starts.partition_point(|&s| s <= t);
    (i > 0 && t < starts[i - 1] + BLOCK).then(|| starts[i - 1])
}

fn usage(conn: &Connection, from: i64, to: i64) -> Result<f64> {
    Ok(conn.query_row(
        "SELECT coalesce(sum(coalesce(cost_api, cost_reported, 0)), 0) FROM usage_event
         WHERE source = 'claude_code' AND ts >= ?1 AND ts <= ?2",
        params![from, to],
        |r| r.get(0),
    )?)
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

/// Ceilings derived from real observations of the last 30 days: `(5 h, weekly)`.
pub fn calibrate(
    conn: &Connection,
    starts: &[i64],
    now: i64,
) -> Result<(Option<f64>, Option<f64>)> {
    let mut st = conn.prepare(
        "SELECT window, used_percent, resets_at, observed_at FROM limit_snapshot
         WHERE tool = 'claude_code' AND is_estimate = 0 AND used_percent >= 5 AND observed_at >= ?1
           AND window IN ('5h', 'weekly')",
    )?;
    let rows: Vec<(String, f64, Option<i64>, i64)> = st
        .query_map([now - 30 * 24 * HOUR], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let (mut five, mut week) = (Vec::new(), Vec::new());
    for (window, pct, reset, at) in rows {
        let start = match (window.as_str(), reset) {
            ("5h", Some(r)) => r - BLOCK,
            ("5h", None) => match block_of(starts, at) {
                Some(s) => s,
                None => continue,
            },
            (_, Some(r)) => r - WEEK,
            (_, None) => at - WEEK,
        };
        let used = usage(conn, start, at)?;
        if used <= 0.0 {
            continue;
        }
        let ceiling = used / (pct / 100.0);
        if window == "5h" {
            five.push(ceiling);
        } else {
            week.push(ceiling);
        }
    }
    Ok((median(five), median(week)))
}

/// Claude plan of the user's active Claude Code subscription (Limits page, Subscriptions), for
/// the estimate when no plan is chosen in Settings. By name first ("Pro", "Max 5x", "Max 20x"),
/// then by the monthly-equivalent price.
pub fn plan_from_subscriptions(conn: &Connection, today_iso: &str) -> Result<Option<String>> {
    let mut st = conn.prepare(
        "SELECT plan, monthly_price / max(period_months, 1) FROM subscription
         WHERE tool = 'claude_code' AND (start_date IS NULL OR start_date <= ?1)
           AND (end_date IS NULL OR end_date >= ?1)
         ORDER BY monthly_price / max(period_months, 1) DESC",
    )?;
    let rows: Vec<(String, f64)> = st
        .query_map([today_iso], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows.into_iter().find_map(|(name, monthly)| {
        let n = name.to_ascii_lowercase().replace([' ', '-', '_'], "");
        let by_name = if n.contains("max") && n.contains("20") {
            Some("max20")
        } else if n.contains("max") {
            Some("max5")
        } else if n.contains("pro") {
            Some("pro")
        } else {
            None
        };
        let by_price = if monthly <= 0.0 {
            None
        } else if monthly < 60.0 {
            Some("pro")
        } else if monthly < 150.0 {
            Some("max5")
        } else {
            Some("max20")
        };
        by_name.or(by_price).map(str::to_string)
    }))
}

/// Settings that drive the estimate.
#[derive(Debug, Clone, Default)]
pub struct PlanSettings {
    /// `pro`, `max5`, `max20`, `custom` or empty.
    pub plan: String,
    pub ceiling_5h: Option<f64>,
    pub ceiling_weekly: Option<f64>,
}

/// Estimated `5h` and `weekly` windows for Claude Code at `now`.
pub fn claude(conn: &Connection, s: &PlanSettings, now: i64) -> Result<Vec<LimitSnapshot>> {
    let mut st = conn.prepare(
        "SELECT ts FROM usage_event WHERE source = 'claude_code' AND ts >= ?1 AND ts <= ?2 ORDER BY ts",
    )?;
    let ts: Vec<i64> = st
        .query_map(params![now - 31 * 24 * HOUR, now], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let starts = blocks(&ts);
    let (cal5, calw) = calibrate(conn, &starts, now)?;
    let def = plan_default(&s.plan);
    let c5 = s
        .ceiling_5h
        .filter(|c| *c > 0.0)
        .or(cal5)
        .or(def.map(|d| d.0));
    let cw = s
        .ceiling_weekly
        .filter(|c| *c > 0.0)
        .or(calw)
        .or(def.map(|d| d.1));
    let plan = (!s.plan.is_empty()).then(|| s.plan.clone());
    let mut out = Vec::new();
    if let Some(c) = c5 {
        let (used, reset) = match block_of(&starts, now) {
            Some(start) => (usage(conn, start, now)? / c * 100.0, Some(start + BLOCK)),
            None => (0.0, None),
        };
        out.push(LimitSnapshot {
            tool: "claude_code".into(),
            window: "5h".into(),
            used_percent: Some(used.min(100.0)),
            window_minutes: Some(300),
            resets_at: reset,
            observed_at: now,
            is_estimate: true,
            origin: "estimate".into(),
            plan: plan.clone(),
        });
    }
    if let Some(c) = cw {
        // Align to the last real weekly reset when one is known.
        let reset: Option<i64> = conn
            .query_row(
                "SELECT max(resets_at) FROM limit_snapshot WHERE tool = 'claude_code' AND window = 'weekly'
                 AND is_estimate = 0 AND resets_at IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        let reset = reset.map(|r| {
            if r > now {
                r
            } else {
                r + ((now - r) / WEEK + 1) * WEEK
            }
        });
        let start = reset.map_or(now - WEEK, |r| r - WEEK);
        out.push(LimitSnapshot {
            tool: "claude_code".into(),
            window: "weekly".into(),
            used_percent: Some((usage(conn, start, now)? / c * 100.0).min(100.0)),
            window_minutes: Some(10_080),
            resets_at: reset,
            observed_at: now,
            is_estimate: true,
            origin: "estimate".into(),
            plan,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_comes_from_the_active_claude_subscription() {
        let db = Db::open_in_memory().unwrap();
        let add = |plan: &str, price: f64, months: i64, start: &str, end: Option<&str>| {
            db.conn
                .execute(
                    "INSERT INTO subscription (tool, plan, monthly_price, currency, start_date, end_date, period_months)
                     VALUES ('claude_code', ?1, ?2, 'USD', ?3, ?4, ?5)",
                    params![plan, price, start, end, months],
                )
                .unwrap();
        };
        let today = "2026-06-15";
        assert_eq!(plan_from_subscriptions(&db.conn, today).unwrap(), None);
        add("Max 20x", 200.0, 1, "2026-01-01", Some("2026-03-01"));
        assert_eq!(plan_from_subscriptions(&db.conn, today).unwrap(), None);
        add("Pro", 20.0, 1, "2026-05-01", None);
        assert_eq!(
            plan_from_subscriptions(&db.conn, today).unwrap().as_deref(),
            Some("pro")
        );
        add("Team", 1200.0, 12, "2026-06-01", None);
        // Highest monthly price wins; a nameless plan falls back to its price ($100/month).
        assert_eq!(
            plan_from_subscriptions(&db.conn, today).unwrap().as_deref(),
            Some("max5")
        );
        add("Max 5x", 100.0, 1, "2026-06-01", None);
        assert_eq!(
            plan_from_subscriptions(&db.conn, today).unwrap().as_deref(),
            Some("max5")
        );
    }
    use crate::db::Db;
    use crate::model::UsageEvent;

    #[test]
    fn rebuilds_windows_like_ccusage() {
        let h = HOUR;
        let ts = [
            10 * h + 1_000,
            11 * h,
            14 * h + 59 * 60_000,
            15 * h + 5,
            26 * h,
        ];
        // 10:00–15:00, then 15:00–20:00 (first request after the window ended), then a gap.
        assert_eq!(blocks(&ts), vec![10 * h, 15 * h, 26 * h]);
        assert_eq!(block_of(&blocks(&ts), 16 * h), Some(15 * h));
        assert_eq!(block_of(&blocks(&ts), 21 * h), None);
    }

    fn ev(i: i64, ts: i64, cost: f64) -> UsageEvent {
        let mut e = UsageEvent::new("claude_code", format!("e{i}"), "claude-sonnet-4-5", ts);
        e.session_id = Some("s".into());
        e.tokens.input = 10;
        e.cost_reported = Some(cost);
        e
    }

    #[test]
    fn plan_default_then_calibration() {
        let now = 1_000 * HOUR + 30 * 60_000;
        let evs: Vec<UsageEvent> = (0..6)
            .map(|i| ev(i, 998 * HOUR + i * 10 * 60_000, 1.0))
            .collect();
        let mut db = crate::testutil::db_with(&evs, "UTC");
        let s = PlanSettings {
            plan: "pro".into(),
            ..Default::default()
        };
        let w = claude(&db.conn, &s, now).unwrap();
        assert_eq!(w[0].window, "5h");
        assert!((w[0].used_percent.unwrap() - 100.0).abs() < 1e-9); // $6 of $6
        assert_eq!(w[0].resets_at, Some(998 * HOUR + BLOCK));
        // A real snapshot said 50% at that point: ceiling becomes $12.
        let tx = db.transaction().unwrap();
        Db::insert_limits(
            &tx,
            &[LimitSnapshot {
                tool: "claude_code".into(),
                window: "5h".into(),
                used_percent: Some(50.0),
                window_minutes: Some(300),
                resets_at: Some(998 * HOUR + BLOCK),
                observed_at: 999 * HOUR,
                is_estimate: false,
                origin: "claude_statusline".into(),
                plan: None,
            }],
        )
        .unwrap();
        tx.commit().unwrap();
        let w = claude(&db.conn, &s, now).unwrap();
        assert!((w[0].used_percent.unwrap() - 50.0).abs() < 1e-9, "{w:?}");
        // Manual calibration wins.
        let s = PlanSettings {
            plan: "custom".into(),
            ceiling_5h: Some(24.0),
            ceiling_weekly: Some(600.0),
        };
        let w = claude(&db.conn, &s, now).unwrap();
        assert!((w[0].used_percent.unwrap() - 25.0).abs() < 1e-9);
        assert!((w[1].used_percent.unwrap() - 1.0).abs() < 1e-9);
        // No plan, no calibration for the weekly window → only the calibrated 5 h window.
        let w = claude(&db.conn, &PlanSettings::default(), now).unwrap();
        assert_eq!(w.len(), 1);
    }
}
