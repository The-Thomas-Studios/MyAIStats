//! "You vs your past self" (F16): compare a date range with the previous period, the same
//! period a year earlier, or any other range.
//!
//! Alignment rules:
//! - a whole calendar month compares with a whole month (previous month, or the same month a
//!   year earlier), whatever their lengths;
//! - a whole calendar year compares with the whole previous year;
//! - a whole week (starting on the user's week start) compares with the previous week, or the
//!   week 52 weeks earlier, so weekdays line up;
//! - any other range compares with a range of the same length right before it, or with the
//!   same dates a year earlier (29 February maps to 28 February).

use anyhow::Result;
use chrono::{Datelike, NaiveDate};
use rusqlite::{params_from_iter, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::query::{self, Calendar, CostMode, Filters, Totals, Where};
use crate::tz::{date_from_day, day_number};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum CompareMode {
    Previous,
    Year,
    Custom,
}

/// An inclusive range of local day numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DayRange {
    pub from: i64,
    pub to: i64,
}

impl DayRange {
    pub fn len(&self) -> i64 {
        self.to - self.from + 1
    }
    pub fn is_empty(&self) -> bool {
        self.to < self.from
    }
}

fn last_of_month(y: i32, m: u32) -> NaiveDate {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .unwrap()
        .pred_opt()
        .unwrap()
}

/// The same date in another year; 29 February becomes 28 February.
fn with_year(d: NaiveDate, y: i32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, d.month(), d.day())
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(y, d.month(), 28).unwrap())
}

fn whole_month(r: DayRange) -> Option<(i32, u32)> {
    let (a, b) = (date_from_day(r.from), date_from_day(r.to));
    (a.day() == 1
        && a.year() == b.year()
        && a.month() == b.month()
        && b == last_of_month(a.year(), a.month()))
    .then(|| (a.year(), a.month()))
}

fn whole_year(r: DayRange) -> Option<i32> {
    let (a, b) = (date_from_day(r.from), date_from_day(r.to));
    (a.ordinal() == 1 && a.year() == b.year() && b.month() == 12 && b.day() == 31).then(|| a.year())
}

fn whole_week(r: DayRange, monday: bool) -> bool {
    let start = if monday { 0 } else { 6 }; // Mon = 0 … Sun = 6
    r.len() == 7 && date_from_day(r.from).weekday().num_days_from_monday() == start
}

/// The range to compare `r` with.
pub fn baseline(r: DayRange, mode: CompareMode, week_starts_monday: bool) -> DayRange {
    match mode {
        CompareMode::Previous | CompareMode::Custom => {
            if let Some((y, m)) = whole_month(r) {
                let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
                DayRange {
                    from: day_number(NaiveDate::from_ymd_opt(py, pm, 1).unwrap()),
                    to: day_number(last_of_month(py, pm)),
                }
            } else if let Some(y) = whole_year(r) {
                DayRange {
                    from: day_number(NaiveDate::from_ymd_opt(y - 1, 1, 1).unwrap()),
                    to: day_number(NaiveDate::from_ymd_opt(y - 1, 12, 31).unwrap()),
                }
            } else {
                DayRange {
                    from: r.from - r.len(),
                    to: r.from - 1,
                }
            }
        }
        CompareMode::Year => {
            if let Some((y, m)) = whole_month(r) {
                DayRange {
                    from: day_number(NaiveDate::from_ymd_opt(y - 1, m, 1).unwrap()),
                    to: day_number(last_of_month(y - 1, m)),
                }
            } else if whole_week(r, week_starts_monday) {
                DayRange {
                    from: r.from - 364,
                    to: r.to - 364,
                }
            } else {
                let (a, b) = (date_from_day(r.from), date_from_day(r.to));
                DayRange {
                    from: day_number(with_year(a, a.year() - 1)),
                    to: day_number(with_year(b, b.year() - 1)),
                }
            }
        }
    }
}

/// Relative change in percent. A zero baseline gives 0 when both are zero and `None`
/// ("new") otherwise.
pub fn pct_change(current: f64, previous: f64) -> Option<f64> {
    if previous == 0.0 {
        return (current == 0.0).then_some(0.0);
    }
    Some((current - previous) / previous.abs() * 100.0)
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PeriodStats {
    pub range: DayRange,
    pub totals: Totals,
    pub sessions: i64,
    pub active_days: i64,
    /// Cost per day, one entry per day of the range.
    pub daily_cost: Vec<f64>,
    /// Tokens per day, one entry per day of the range.
    pub daily_tokens: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Changes {
    #[ts(optional)]
    pub cost: Option<f64>,
    #[ts(optional)]
    pub tokens: Option<f64>,
    #[ts(optional)]
    pub events: Option<f64>,
    #[ts(optional)]
    pub sessions: Option<f64>,
    #[ts(optional)]
    pub active_days: Option<f64>,
    #[ts(optional)]
    pub cost_per_active_day: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Comparison {
    pub mode: CompareMode,
    pub current: PeriodStats,
    pub previous: PeriodStats,
    pub changes: Changes,
    /// The baseline has no usage at all.
    pub previous_empty: bool,
}

fn period(conn: &Connection, f: &Filters, r: DayRange, mode: CostMode) -> Result<PeriodStats> {
    let mut f = f.clone();
    f.from_day = Some(r.from);
    f.to_day = Some(r.to);
    let totals = query::totals(conn, &f, mode)?;
    let w = Where::new(&f, false, true);
    let n = r.len().max(0) as usize;
    let (mut daily_cost, mut daily_tokens) = (vec![0.0; n], vec![0i64; n]);
    let mut active_days = 0;
    {
        let mut st = conn.prepare(&format!(
            "SELECT day, sum({}), sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h)
             FROM {} {} GROUP BY day",
            mode.col(),
            w.from,
            w.sql
        ))?;
        let mut q = st.query(params_from_iter(w.params.iter()))?;
        while let Some(row) = q.next()? {
            let i = (row.get::<_, i64>(0)? - r.from) as usize;
            if i < n {
                daily_cost[i] = row.get::<_, Option<f64>>(1)?.unwrap_or(0.0);
                daily_tokens[i] = row.get::<_, Option<i64>>(2)?.unwrap_or(0);
                active_days += 1;
            }
        }
    }
    let sw = Where::new(&f, true, true);
    let sessions: i64 = conn.query_row(
        &format!("SELECT count(*) FROM session {}", sw.sql),
        params_from_iter(sw.params.iter()),
        |r| r.get(0),
    )?;
    Ok(PeriodStats {
        range: r,
        totals,
        sessions,
        active_days,
        daily_cost,
        daily_tokens,
    })
}

/// Compare `current` (default: the filter's range, else the last 30 days) with its baseline,
/// or with `custom` in custom mode.
pub fn compare(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    cmp: CompareMode,
    custom: Option<DayRange>,
    cal: Calendar,
) -> Result<Comparison> {
    let to = f.to_day.unwrap_or(cal.today);
    let from = f.from_day.unwrap_or(to - 29).min(to);
    let cur = DayRange { from, to };
    let base = match (cmp, custom) {
        (CompareMode::Custom, Some(c)) if !c.is_empty() => c,
        _ => baseline(cur, cmp, cal.week_starts_monday),
    };
    let current = period(conn, f, cur, mode)?;
    let previous = period(conn, f, base, mode)?;
    let per_day = |p: &PeriodStats| {
        if p.active_days > 0 {
            p.totals.cost / p.active_days as f64
        } else {
            0.0
        }
    };
    let changes = Changes {
        cost: pct_change(current.totals.cost, previous.totals.cost),
        tokens: pct_change(
            current.totals.tokens.total as f64,
            previous.totals.tokens.total as f64,
        ),
        events: pct_change(current.totals.events as f64, previous.totals.events as f64),
        sessions: pct_change(current.sessions as f64, previous.sessions as f64),
        active_days: pct_change(current.active_days as f64, previous.active_days as f64),
        cost_per_active_day: pct_change(per_day(&current), per_day(&previous)),
    };
    let previous_empty = previous.totals.events == 0;
    Ok(Comparison {
        mode: cmp,
        current,
        previous,
        changes,
        previous_empty,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> i64 {
        day_number(NaiveDate::from_ymd_opt(y, m, day).unwrap())
    }
    fn r(a: i64, b: i64) -> DayRange {
        DayRange { from: a, to: b }
    }

    #[test]
    fn months_align_whatever_their_length() {
        // March vs February (28 days), and a leap February vs January.
        let mar = r(d(2026, 3, 1), d(2026, 3, 31));
        assert_eq!(
            baseline(mar, CompareMode::Previous, true),
            r(d(2026, 2, 1), d(2026, 2, 28))
        );
        let feb = r(d(2028, 2, 1), d(2028, 2, 29));
        assert_eq!(
            baseline(feb, CompareMode::Previous, true),
            r(d(2028, 1, 1), d(2028, 1, 31))
        );
        // January → previous December.
        let jan = r(d(2027, 1, 1), d(2027, 1, 31));
        assert_eq!(
            baseline(jan, CompareMode::Previous, true),
            r(d(2026, 12, 1), d(2026, 12, 31))
        );
        // A leap February a year back is 28 days long.
        assert_eq!(
            baseline(feb, CompareMode::Year, true),
            r(d(2027, 2, 1), d(2027, 2, 28))
        );
        let dec = r(d(2026, 12, 1), d(2026, 12, 31));
        assert_eq!(
            baseline(dec, CompareMode::Year, true),
            r(d(2025, 12, 1), d(2025, 12, 31))
        );
    }

    #[test]
    fn years_weeks_and_plain_ranges() {
        let y = r(d(2028, 1, 1), d(2028, 12, 31)); // leap year, 366 days
        assert_eq!(
            baseline(y, CompareMode::Previous, true),
            r(d(2027, 1, 1), d(2027, 12, 31))
        );
        // Monday 2026-12-07 … Sunday 12-13 is a whole week when weeks start on Monday.
        let wk = r(d(2026, 12, 7), d(2026, 12, 13));
        assert_eq!(
            baseline(wk, CompareMode::Previous, true),
            r(d(2026, 11, 30), d(2026, 12, 6))
        );
        let ly = baseline(wk, CompareMode::Year, true);
        assert_eq!(ly, r(d(2025, 12, 8), d(2025, 12, 14)));
        assert_eq!(
            date_from_day(ly.from).weekday(),
            chrono::Weekday::Mon,
            "weekdays line up"
        );
        // With Sunday weeks the same days are not a whole week: plain date shift a year back.
        assert_eq!(
            baseline(wk, CompareMode::Year, false),
            r(d(2025, 12, 7), d(2025, 12, 13))
        );
        // Sunday 12-06 … Saturday 12-12 is a whole Sunday week.
        let sw = r(d(2026, 12, 6), d(2026, 12, 12));
        assert_eq!(
            baseline(sw, CompareMode::Year, false),
            r(d(2025, 12, 7), d(2025, 12, 13))
        );
        // 10 days → the 10 days before.
        let p = r(d(2026, 3, 5), d(2026, 3, 14));
        assert_eq!(
            baseline(p, CompareMode::Previous, true),
            r(d(2026, 2, 23), d(2026, 3, 4))
        );
        // 29 February a year back is 28 February.
        let leap = r(d(2028, 2, 20), d(2028, 2, 29));
        assert_eq!(
            baseline(leap, CompareMode::Year, true),
            r(d(2027, 2, 20), d(2027, 2, 28))
        );
        // Month to date: 1–14 December vs 1–14 December a year earlier.
        let mtd = r(d(2026, 12, 1), d(2026, 12, 14));
        assert_eq!(
            baseline(mtd, CompareMode::Year, true),
            r(d(2025, 12, 1), d(2025, 12, 14))
        );
    }

    #[test]
    fn change_math_with_zero_baselines() {
        assert_eq!(pct_change(150.0, 100.0), Some(50.0));
        assert_eq!(pct_change(50.0, 100.0), Some(-50.0));
        assert_eq!(pct_change(0.0, 100.0), Some(-100.0));
        assert_eq!(pct_change(0.0, 0.0), Some(0.0));
        assert_eq!(pct_change(10.0, 0.0), None);
        assert!((pct_change(1.0, 3.0).unwrap() + 66.666_666_666_666_67).abs() < 1e-9);
    }

    #[test]
    fn compare_queries_and_empty_baseline() {
        use crate::model::UsageEvent;
        use chrono::TimeZone;
        let ts = |y, m, dd| {
            chrono::Utc
                .with_ymd_and_hms(y, m, dd, 12, 0, 0)
                .unwrap()
                .timestamp_millis()
        };
        let mut evs = Vec::new();
        for (i, (y, m, dd, cost)) in [
            (2026, 12, 3, 2.0),
            (2026, 12, 3, 1.0),
            (2026, 12, 10, 3.0),
            (2026, 11, 20, 4.0),
        ]
        .into_iter()
        .enumerate()
        {
            let mut e = UsageEvent::new("codex", format!("k{i}"), "gpt-5", ts(y, m, dd));
            e.session_id = Some(format!("s{i}"));
            e.tokens.input = 100;
            e.cost_reported = Some(cost);
            evs.push(e);
        }
        let db = crate::testutil::db_with(&evs, "UTC");
        let cal = Calendar {
            today: d(2026, 12, 14),
            week_starts_monday: true,
        };
        let f = Filters {
            from_day: Some(d(2026, 12, 1)),
            to_day: Some(d(2026, 12, 14)),
            ..Default::default()
        };
        let c = compare(
            &db.conn,
            &f,
            CostMode::Reported,
            CompareMode::Previous,
            None,
            cal,
        )
        .unwrap();
        assert_eq!(c.previous.range, r(d(2026, 11, 17), d(2026, 11, 30)));
        assert_eq!((c.current.totals.cost, c.previous.totals.cost), (6.0, 4.0));
        assert_eq!(c.changes.cost, Some(50.0));
        assert_eq!((c.current.active_days, c.current.sessions), (2, 3));
        assert_eq!(c.current.daily_cost.len(), 14);
        assert_eq!(c.current.daily_cost[2], 3.0);
        assert_eq!(c.previous.daily_cost[3], 4.0);
        // Per active day: 3.0 vs 4.0.
        assert_eq!(c.changes.cost_per_active_day, Some(-25.0));
        // A year back there is nothing.
        let y = compare(
            &db.conn,
            &f,
            CostMode::Reported,
            CompareMode::Year,
            None,
            cal,
        )
        .unwrap();
        assert!(y.previous_empty);
        assert_eq!(y.changes.cost, None);
        // A custom baseline is used as given.
        let custom = r(d(2026, 11, 1), d(2026, 11, 30));
        let cu = compare(
            &db.conn,
            &f,
            CostMode::Reported,
            CompareMode::Custom,
            Some(custom),
            cal,
        )
        .unwrap();
        assert_eq!(cu.previous.range, custom);
        assert_eq!(cu.previous.daily_cost.len(), 30);
    }
}
