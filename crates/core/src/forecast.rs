//! F6: month-end spend forecast (weekday seasonality + bootstrap range) and the time a limit
//! window reaches 100% at the current pace.

use anyhow::Result;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::query::{
    bucket_start, budgets, next_bucket, BudgetKind, BudgetPeriod, CostMode, Granularity,
    LimitWindow,
};

/// One day of spend.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DayValue {
    pub day: i64,
    pub cost: f64,
    pub tokens: f64,
}

/// Monday-based weekday of a local day number (0 = Monday).
pub fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

/// Dense daily totals for `from..=to` (missing days are zero), optionally for one tool.
pub fn daily_values(
    conn: &Connection,
    mode: CostMode,
    from: i64,
    to: i64,
    tool: Option<&str>,
) -> Result<Vec<DayValue>> {
    let sql = format!(
        "SELECT day, sum({c}), sum(input+output+reasoning+cache_read+cache_write_5m+cache_write_1h)
         FROM daily_rollup WHERE day BETWEEN ?1 AND ?2 AND (?3 IS NULL OR source = ?3) GROUP BY day",
        c = mode.col()
    );
    let mut out: Vec<DayValue> = (from..=to)
        .map(|day| DayValue {
            day,
            ..Default::default()
        })
        .collect();
    let mut st = conn.prepare_cached(&sql)?;
    let rows = st.query_map(params![from, to, tool], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, f64>(1)?,
            r.get::<_, f64>(2)?,
        ))
    })?;
    for row in rows {
        let (day, cost, tokens) = row?;
        if let Some(v) = out.get_mut((day - from) as usize) {
            v.cost = cost;
            v.tokens = tokens;
        }
    }
    Ok(out)
}

/// First day with any usage (optionally for one tool).
pub fn first_day(conn: &Connection, tool: Option<&str>) -> Result<Option<i64>> {
    Ok(conn.query_row(
        "SELECT min(day) FROM daily_rollup WHERE ?1 IS NULL OR source = ?1",
        params![tool],
        |r| r.get(0),
    )?)
}

/// Small deterministic PRNG (xorshift64*), so forecasts are reproducible.
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

/// Result of projecting the rest of a period.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection {
    /// Expected amount still to come.
    pub expected: f64,
    pub p10: f64,
    pub p90: f64,
    /// Expected amount per remaining day, in order.
    pub seasonal: bool,
}

/// Minimum days of history for weekday seasonality.
pub const SEASONAL_MIN_DAYS: usize = 14;
const BOOTSTRAP: usize = 600;

/// Project `remaining` days (`(day, weight)`; weight < 1 for the rest of today) from `history`
/// (`(day, value)` of complete days). Expected value uses the weekday factor (that weekday's
/// average / overall average) when there are ≥ 14 days of history, else the flat average; the
/// range is the 10th–90th percentile of a bootstrap that resamples daily values (same weekday
/// when seasonal).
pub fn project(
    history: &[(i64, f64)],
    remaining: &[(i64, f64)],
    seed: u64,
) -> (Projection, Vec<f64>) {
    if history.is_empty() || remaining.is_empty() {
        return (
            Projection {
                expected: 0.0,
                p10: 0.0,
                p90: 0.0,
                seasonal: false,
            },
            vec![0.0; remaining.len()],
        );
    }
    let mean = history.iter().map(|h| h.1).sum::<f64>() / history.len() as f64;
    let seasonal = history.len() >= SEASONAL_MIN_DAYS && mean > 0.0;
    let mut by_dow: [Vec<f64>; 7] = Default::default();
    for &(d, v) in history {
        by_dow[weekday(d)].push(v);
    }
    let factor = |dow: usize| -> f64 {
        if !seasonal || by_dow[dow].is_empty() {
            return 1.0;
        }
        (by_dow[dow].iter().sum::<f64>() / by_dow[dow].len() as f64) / mean
    };
    let per_day: Vec<f64> = remaining
        .iter()
        .map(|&(d, w)| mean * factor(weekday(d)) * w)
        .collect();
    let expected: f64 = per_day.iter().sum();
    let all: Vec<f64> = history.iter().map(|h| h.1).collect();
    let mut rng = Rng::new(seed);
    let mut samples: Vec<f64> = (0..BOOTSTRAP)
        .map(|_| {
            remaining
                .iter()
                .map(|&(d, w)| {
                    let pool = if seasonal && !by_dow[weekday(d)].is_empty() {
                        &by_dow[weekday(d)]
                    } else {
                        &all
                    };
                    pool[rng.below(pool.len())] * w
                })
                .sum()
        })
        .collect();
    samples.sort_by(|a, b| a.total_cmp(b));
    let pct = |p: f64| samples[((samples.len() - 1) as f64 * p).round() as usize];
    let (p10, p90) = (pct(0.1).min(expected), pct(0.9).max(expected));
    (
        Projection {
            expected,
            p10,
            p90,
            seasonal,
        },
        per_day,
    )
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Range {
    pub spent: f64,
    pub expected: f64,
    pub low: f64,
    pub high: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BudgetForecast {
    pub budget_id: i64,
    pub kind: BudgetKind,
    pub amount: f64,
    /// Day the expected cumulative spend passes the budget (today if already over).
    pub exceed_day: Option<i64>,
    pub already_over: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MonthForecast {
    /// `None` = all tools.
    pub tool: Option<String>,
    pub month_start: i64,
    pub month_end: i64,
    /// Complete days of history the forecast is based on.
    pub history_days: i64,
    pub seasonal: bool,
    pub cost: Range,
    pub tokens: Range,
    pub budgets: Vec<BudgetForecast>,
}

/// Forecast the current month for all tools (`tool = None`) or one tool. `None` when there is
/// no history at all.
pub fn month_forecast(
    conn: &Connection,
    mode: CostMode,
    today: i64,
    day_fraction: f64,
    tool: Option<&str>,
) -> Result<Option<MonthForecast>> {
    let Some(first) = first_day(conn, tool)? else {
        return Ok(None);
    };
    let month_start = bucket_start(today, Granularity::Month, true);
    let month_end = next_bucket(month_start, Granularity::Month) - 1;
    let hist_from = (today - 28).min(month_start).max(first);
    let values = daily_values(conn, mode, hist_from.min(month_start), today, tool)?;
    let history_cost: Vec<(i64, f64)> = values
        .iter()
        .filter(|v| v.day >= hist_from && v.day < today)
        .map(|v| (v.day, v.cost))
        .collect();
    let history_tokens: Vec<(i64, f64)> = values
        .iter()
        .filter(|v| v.day >= hist_from && v.day < today)
        .map(|v| (v.day, v.tokens))
        .collect();
    let spent_cost: f64 = values
        .iter()
        .filter(|v| v.day >= month_start)
        .map(|v| v.cost)
        .sum();
    let spent_tokens: f64 = values
        .iter()
        .filter(|v| v.day >= month_start)
        .map(|v| v.tokens)
        .sum();
    let f = day_fraction.clamp(0.0, 1.0);
    let mut remaining = vec![(today, 1.0 - f)];
    remaining.extend((today + 1..=month_end).map(|d| (d, 1.0)));
    // With no complete day yet, today so far is the only evidence: scale it to a full day.
    let (hc, ht) = if history_cost.is_empty() {
        let t = values.last().copied().unwrap_or_default();
        let s = f.max(0.05);
        (vec![(today, t.cost / s)], vec![(today, t.tokens / s)])
    } else {
        (history_cost, history_tokens)
    };
    let seed = (today as u64).wrapping_mul(31) ^ tool.map_or(0, |t| t.len() as u64);
    let (pc, per_day_cost) = project(&hc, &remaining, seed);
    let (pt, per_day_tokens) = project(&ht, &remaining, seed ^ 0x9e37);
    let cost = Range {
        spent: spent_cost,
        expected: spent_cost + pc.expected,
        low: spent_cost + pc.p10,
        high: spent_cost + pc.p90,
    };
    let tokens = Range {
        spent: spent_tokens,
        expected: spent_tokens + pt.expected,
        low: spent_tokens + pt.p10,
        high: spent_tokens + pt.p90,
    };
    let mut bf = Vec::new();
    for b in budgets(conn)? {
        if b.period != BudgetPeriod::Monthly || b.tool.as_deref() != tool {
            continue;
        }
        let (spent, per_day) = match b.kind {
            BudgetKind::Usd => (spent_cost, &per_day_cost),
            BudgetKind::Tokens => (spent_tokens, &per_day_tokens),
        };
        let already = spent > b.amount;
        let mut cum = spent;
        let mut exceed = already.then_some(today);
        if !already {
            for (i, &(d, _)) in remaining.iter().enumerate() {
                cum += per_day[i];
                if cum > b.amount {
                    exceed = Some(d);
                    break;
                }
            }
        }
        bf.push(BudgetForecast {
            budget_id: b.id.unwrap_or_default(),
            kind: b.kind,
            amount: b.amount,
            exceed_day: exceed,
            already_over: already,
        });
    }
    Ok(Some(MonthForecast {
        tool: tool.map(str::to_string),
        month_start,
        month_end,
        history_days: hc.len() as i64,
        seasonal: pc.seasonal,
        cost,
        tokens,
        budgets: bf,
    }))
}

// ------------------------------------------------------------------------------- limit pace

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LimitForecast {
    pub tool: String,
    pub window: String,
    pub used_percent: f64,
    /// Percent per hour at the current pace.
    pub rate_per_hour: Option<f64>,
    /// When the window reaches 100% at this pace (UTC ms).
    pub hits_at: Option<i64>,
    pub resets_at: Option<i64>,
    /// True when `hits_at` comes before the reset.
    pub hits_before_reset: bool,
    /// `snapshots` (slope of recent observations) or `usage` (share of the window's spend made
    /// in the last hour).
    pub basis: String,
    /// Less than an hour to the reset and little of the window used: what is left is lost at
    /// the reset, so now is a good time for a heavy task.
    pub use_now: bool,
}

/// "Little used": below this percent an hour before the reset, the rest of the window is lost.
pub const USE_NOW_BELOW: f64 = 50.0;

/// Least-squares slope (per ms) of `(t, y)` points.
pub fn slope(points: &[(i64, f64)]) -> Option<f64> {
    if points.len() < 2 {
        return None;
    }
    let n = points.len() as f64;
    let t0 = points[0].0 as f64;
    let mx = points.iter().map(|p| p.0 as f64 - t0).sum::<f64>() / n;
    let my = points.iter().map(|p| p.1).sum::<f64>() / n;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for p in points {
        let dx = p.0 as f64 - t0 - mx;
        sxy += dx * (p.1 - my);
        sxx += dx * dx;
    }
    (sxx > 0.0).then_some(sxy / sxx)
}

/// When `used` reaches 100 at `rate_per_ms`.
pub fn hit_time(used: f64, rate_per_ms: f64, now: i64) -> Option<i64> {
    if used >= 100.0 {
        return Some(now);
    }
    (rate_per_ms > 0.0).then(|| now + ((100.0 - used) / rate_per_ms) as i64)
}

const HOUR: i64 = 3_600_000;

/// Pace of every limit window that has a percentage.
pub fn limit_forecasts(
    conn: &Connection,
    windows: &[LimitWindow],
    now: i64,
) -> Result<Vec<LimitForecast>> {
    let mut out = Vec::new();
    for w in windows {
        let Some(used) = w.used_percent else { continue };
        // Observations of the current window in the last hour; for weekly windows the last day,
        // so the forecast does not swing with every busy hour.
        let window_start = match (w.resets_at, w.window_minutes) {
            (Some(r), Some(m)) => Some(r - m * 60_000),
            _ => None,
        };
        let long = w.window != "5h" && w.window_minutes.is_none_or(|m| m > 300);
        let (lookback, min_span) = if long {
            (24 * HOUR, HOUR)
        } else {
            (HOUR, 5 * 60_000)
        };
        let pts: Vec<(i64, f64)> = w
            .history
            .iter()
            .filter(|p| p.at >= now - lookback && window_start.is_none_or(|s| p.at >= s))
            .map(|p| (p.at, p.used_percent))
            .collect();
        let span = pts.last().map_or(0, |l| l.0) - pts.first().map_or(0, |f| f.0);
        let (rate, basis) = match slope(&pts).filter(|_| span >= min_span) {
            Some(r) => (Some(r.max(0.0)), "snapshots"),
            None => {
                // Share of this window's spend made in the lookback.
                let start = window_start.unwrap_or(now - w.window_minutes.unwrap_or(300) * 60_000);
                let from = (now - lookback).max(start);
                let (recent, window): (f64, f64) = conn.query_row(
                    "SELECT coalesce(sum(CASE WHEN ts >= ?3 THEN coalesce(cost_api,0) END),0),
                            coalesce(sum(coalesce(cost_api,0)),0)
                     FROM usage_event WHERE source = ?1 AND ts >= ?2 AND ts <= ?4",
                    params![w.tool, start, from, now],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                if window > 0.0 && used > 0.0 && now > from {
                    (Some(used * recent / window / (now - from) as f64), "usage")
                } else {
                    (None, "usage")
                }
            }
        };
        // A full window has nothing left to forecast: it waits for the reset.
        let hits = rate
            .filter(|_| used < 100.0)
            .and_then(|r| hit_time(used, r, now));
        out.push(LimitForecast {
            tool: w.tool.clone(),
            window: w.window.clone(),
            used_percent: used,
            rate_per_hour: rate.map(|r| r * HOUR as f64),
            hits_before_reset: match (hits, w.resets_at) {
                (Some(h), Some(r)) => h < r,
                (Some(_), None) => true,
                _ => false,
            },
            hits_at: hits,
            resets_at: w.resets_at,
            basis: basis.into(),
            use_now: w
                .resets_at
                .is_some_and(|r| r > now && r - now <= HOUR && used < USE_NOW_BELOW),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hist(values: &[f64], start: i64) -> Vec<(i64, f64)> {
        values
            .iter()
            .enumerate()
            .map(|(i, v)| (start + i as i64, *v))
            .collect()
    }

    #[test]
    fn flat_history_projects_the_average() {
        let h = hist(&[10.0; 28], 0);
        let rem: Vec<(i64, f64)> = (28..38).map(|d| (d, 1.0)).collect();
        let (p, per_day) = project(&h, &rem, 7);
        assert!((p.expected - 100.0).abs() < 1e-9);
        assert_eq!((p.p10, p.p90), (100.0, 100.0));
        assert!(per_day.iter().all(|v| (*v - 10.0).abs() < 1e-9));
        assert!(p.seasonal);
    }

    #[test]
    fn weekday_pattern_is_kept() {
        // Day 4 is a Monday (1970-01-05). Weekdays 10, weekends 0.
        let h: Vec<(i64, f64)> = (4..32)
            .map(|d| (d, if weekday(d) < 5 { 10.0 } else { 0.0 }))
            .collect();
        let rem = vec![(32, 1.0), (37, 1.0)]; // Saturday? check below
        let (p, per_day) = project(&h, &rem, 1);
        let expect: Vec<f64> = rem
            .iter()
            .map(|&(d, _)| if weekday(d) < 5 { 10.0 } else { 0.0 })
            .collect();
        for (a, b) in per_day.iter().zip(&expect) {
            assert!((a - b).abs() < 1e-9, "{per_day:?} vs {expect:?}");
        }
        assert!((p.expected - expect.iter().copied().sum::<f64>()).abs() < 1e-9);
        // Same-weekday bootstrap: no spread at all.
        assert_eq!(p.p10, p.p90);
    }

    #[test]
    fn rising_history_has_a_range() {
        let h: Vec<(i64, f64)> = (0..28).map(|d| (d, d as f64)).collect();
        let rem: Vec<(i64, f64)> = (28..31).map(|d| (d, 1.0)).collect();
        let (p, _) = project(&h, &rem, 3);
        assert!(p.p10 < p.expected && p.expected < p.p90, "{p:?}");
        // Same weekdays averaged 10.5, 11.5 and 12.5.
        assert!((p.expected - 34.5).abs() < 1e-9, "{p:?}");
    }

    #[test]
    fn too_little_data_is_flat_and_empty_is_zero() {
        let h = hist(&[4.0, 8.0, 0.0], 10);
        let (p, _) = project(&h, &[(13, 1.0), (14, 0.5)], 5);
        assert!(!p.seasonal);
        assert!((p.expected - 6.0).abs() < 1e-9);
        let (p, _) = project(&[], &[(1, 1.0)], 5);
        assert_eq!(p.expected, 0.0);
    }

    #[test]
    fn hit_time_and_slope() {
        let pts = vec![(0, 10.0), (600_000, 15.0), (1_200_000, 20.0)];
        let s = slope(&pts).unwrap();
        assert!((s * 60_000.0 - 0.5).abs() < 1e-9); // 0.5 % per minute
        assert_eq!(hit_time(20.0, s, 1_200_000), Some(1_200_000 + 160 * 60_000));
        assert_eq!(hit_time(100.0, 0.0, 5), Some(5));
        assert_eq!(hit_time(50.0, 0.0, 5), None);
    }
}
