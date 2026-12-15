//! Overview cards, time patterns, streaks and projects.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use chrono::Datelike;
use rusqlite::{params_from_iter, Connection};
use serde::Serialize;
use ts_rs::TS;

use super::{
    bucket_start, daily, int, session_row, Calendar, CostMode, Filters, Granularity, SessionRow,
    TokenSums, Totals, Where, SESSION_COLS, TOKEN_SUMS,
};
use crate::tz::{date_from_day, day_number};

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PeriodCard {
    pub from_day: i64,
    pub to_day: i64,
    pub tokens: i64,
    pub cost: f64,
    /// Same length period just before (for the trend arrow).
    pub prev_tokens: i64,
    pub prev_cost: f64,
    /// Daily totals inside the period (sparkline).
    pub spark: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DayValue {
    pub day: i64,
    pub tokens: i64,
    pub cost: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Streaks {
    /// Consecutive active days ending today (or yesterday).
    pub current: i64,
    pub longest: i64,
    pub longest_from: Option<i64>,
    pub longest_to: Option<i64>,
    pub active_days: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Overview {
    pub today: PeriodCard,
    pub week: PeriodCard,
    pub month: PeriodCard,
    pub all_time: Totals,
    pub first_day: Option<i64>,
    pub most_expensive_session: Option<SessionRow>,
    pub most_active_day: Option<DayValue>,
    pub streaks: Streaks,
    /// Last 30 days, for the hero chart.
    pub last30: Vec<DayValue>,
    pub sessions: i64,
}

fn card(days: &BTreeMap<i64, (TokenSums, f64)>, from: i64, to: i64) -> PeriodCard {
    let len = to - from + 1;
    let sum = |a: i64, b: i64| {
        days.range(a..=b)
            .fold((0i64, 0.0), |acc, (_, (t, c))| (acc.0 + t.total, acc.1 + c))
    };
    let (tokens, cost) = sum(from, to);
    let (prev_tokens, prev_cost) = sum(from - len, from - 1);
    let spark = (from..=to)
        .map(|d| days.get(&d).map_or(0.0, |x| x.0.total as f64))
        .collect();
    PeriodCard {
        from_day: from,
        to_day: to,
        tokens,
        cost,
        prev_tokens,
        prev_cost,
        spark,
    }
}

pub(crate) fn streaks(active: &BTreeSet<i64>, today: i64) -> Streaks {
    let (mut longest, mut lf, mut lt) = (0i64, None, None);
    let (mut run, mut start, mut prev) = (0i64, 0i64, i64::MIN);
    for &d in active {
        if prev != i64::MIN && d == prev + 1 {
            run += 1;
        } else {
            run = 1;
            start = d;
        }
        if run > longest {
            longest = run;
            lf = Some(start);
            lt = Some(d);
        }
        prev = d;
    }
    let mut current = 0;
    let mut d = if active.contains(&today) {
        today
    } else {
        today - 1
    };
    while active.contains(&d) {
        current += 1;
        d -= 1;
    }
    Streaks {
        current,
        longest,
        longest_from: lf,
        longest_to: lt,
        active_days: active.len() as i64,
    }
}

/// Overview cards. The date range of `f` is ignored (cards are fixed periods); the other
/// filters apply.
pub fn overview(conn: &Connection, f: &Filters, mode: CostMode, cal: Calendar) -> Result<Overview> {
    let mut nf = f.clone();
    nf.from_day = None;
    nf.to_day = None;
    let days = daily(conn, &nf, mode)?;
    let t = cal.today;
    let week_from = bucket_start(t, Granularity::Week, cal.week_starts_monday);
    let month_from = bucket_start(t, Granularity::Month, cal.week_starts_monday);
    let all_time = super::totals(conn, &nf, mode)?;
    let most_active_day = days
        .iter()
        .max_by_key(|(_, (tk, _))| tk.total)
        .map(|(d, (tk, c))| DayValue {
            day: *d,
            tokens: tk.total,
            cost: *c,
        });
    let active: BTreeSet<i64> = days
        .iter()
        .filter(|(_, (tk, _))| tk.total > 0)
        .map(|(d, _)| *d)
        .collect();
    let ws = Where::new(&nf, true, false);
    let most_expensive_session = conn
        .query_row(
            &format!(
                "SELECT {SESSION_COLS} FROM session {} ORDER BY {} DESC LIMIT 1",
                ws.sql,
                mode.col()
            ),
            params_from_iter(ws.params.clone()),
            |r| session_row(r, mode),
        )
        .ok();
    let sessions = conn.query_row(
        &format!("SELECT count(*) FROM session {}", ws.sql),
        params_from_iter(ws.params),
        |r| r.get(0),
    )?;
    let last30 = (t - 29..=t)
        .map(|d| {
            let (tk, c) = days.get(&d).copied().unwrap_or_default();
            DayValue {
                day: d,
                tokens: tk.total,
                cost: c,
            }
        })
        .collect();
    Ok(Overview {
        today: card(&days, t, t),
        week: card(&days, week_from, t),
        month: card(&days, month_from, t),
        all_time,
        first_day: days.keys().next().copied(),
        most_expensive_session,
        most_active_day,
        streaks: streaks(&active, t),
        last30,
        sessions,
    })
}

// ------------------------------------------------------------------------------- time

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TimePatterns {
    pub year: i32,
    /// Years with any data (for the switcher), newest first.
    pub years: Vec<i32>,
    /// Every active day of `year`.
    pub calendar: Vec<DayValue>,
    /// `[weekday 0=Mon][hour]` total tokens (filters incl. date range applied).
    pub hour_dow: Vec<Vec<f64>>,
    pub weekday: Vec<f64>,
    pub hours: Vec<f64>,
    /// `night_owl`, `early_bird`, `nine_to_five`, `evening`, `around_the_clock`, or `none`.
    pub chronotype: String,
    pub streaks: Streaks,
    pub session_avg_ms: i64,
    pub session_median_ms: i64,
    pub longest_session: Option<SessionRow>,
}

/// Classify a 24-hour token distribution.
pub fn chronotype(hours: &[f64]) -> &'static str {
    let tot: f64 = hours.iter().sum();
    if tot <= 0.0 {
        return "none";
    }
    let share = |a: usize, b: usize| (a..b).map(|h| hours[h]).sum::<f64>() / tot;
    let night = share(0, 5);
    let early = share(5, 9);
    let office = share(9, 18);
    let evening = share(18, 24);
    let max = hours.iter().cloned().fold(0.0, f64::max);
    if max / tot < 0.07 && hours.iter().filter(|h| **h > 0.0).count() >= 20 {
        "around_the_clock"
    } else if night >= 0.25 {
        "night_owl"
    } else if early >= 0.25 {
        "early_bird"
    } else if office >= 0.6 {
        "nine_to_five"
    } else if evening >= 0.4 {
        "evening"
    } else {
        "nine_to_five"
    }
}

pub fn time_patterns(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    year: Option<i32>,
    cal: Calendar,
) -> Result<TimePatterns> {
    // Calendar and streaks ignore the date range; the hour/weekday charts honour it.
    let mut nf = f.clone();
    nf.from_day = None;
    nf.to_day = None;
    let days = daily(conn, &nf, mode)?;
    let mut years: Vec<i32> = days
        .keys()
        .map(|d| date_from_day(*d).year())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .rev()
        .collect();
    let this_year = date_from_day(cal.today).year();
    if years.is_empty() {
        years.push(this_year);
    }
    let year = year.unwrap_or(this_year);
    let y0 = day_number(chrono::NaiveDate::from_ymd_opt(year, 1, 1).unwrap());
    let y1 = day_number(chrono::NaiveDate::from_ymd_opt(year, 12, 31).unwrap());
    let calendar = days
        .range(y0..=y1)
        .map(|(d, (t, c))| DayValue {
            day: *d,
            tokens: t.total,
            cost: *c,
        })
        .collect();
    let active: BTreeSet<i64> = days
        .iter()
        .filter(|(_, (t, _))| t.total > 0)
        .map(|(d, _)| *d)
        .collect();

    let w = Where::new(f, false, true);
    let mut st = conn.prepare(&format!(
        "SELECT dow, hour, sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h)
         FROM {} {} GROUP BY dow, hour",
        w.from, w.sql
    ))?;
    let mut hour_dow = vec![vec![0.0; 24]; 7];
    for r in st.query_map(params_from_iter(w.params), |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, f64>(2)?,
        ))
    })? {
        let (d, h, v) = r?;
        if (0..7).contains(&d) && (0..24).contains(&h) {
            hour_dow[d as usize][h as usize] += v;
        }
    }
    let weekday: Vec<f64> = hour_dow.iter().map(|r| r.iter().sum()).collect();
    let hours: Vec<f64> = (0..24)
        .map(|h| hour_dow.iter().map(|r| r[h]).sum())
        .collect();

    // Session lengths (active time) in the filtered range.
    let ws = Where::new(f, true, true);
    let mut st = conn.prepare(&format!(
        "SELECT active_ms FROM session {} ORDER BY active_ms",
        ws.sql
    ))?;
    let lens: Vec<i64> = st
        .query_map(params_from_iter(ws.params.clone()), |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let session_avg_ms = if lens.is_empty() {
        0
    } else {
        lens.iter().sum::<i64>() / lens.len() as i64
    };
    let session_median_ms = match lens.len() {
        0 => 0,
        n if n % 2 == 1 => lens[n / 2],
        n => (lens[n / 2 - 1] + lens[n / 2]) / 2,
    };
    let longest_session = conn
        .query_row(
            &format!(
                "SELECT {SESSION_COLS} FROM session {} ORDER BY active_ms DESC LIMIT 1",
                ws.sql
            ),
            params_from_iter(ws.params),
            |r| super::session_row(r, mode),
        )
        .ok();
    Ok(TimePatterns {
        year,
        years,
        calendar,
        chronotype: chronotype(&hours).into(),
        hour_dow,
        weekday,
        hours,
        streaks: streaks(&active, cal.today),
        session_avg_ms,
        session_median_ms,
        longest_session,
    })
}

// ------------------------------------------------------------------------------- projects

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProjectRow {
    pub name: String,
    /// Up to three folders that map to this project (worktrees collapsed).
    pub paths: Vec<String>,
    pub tokens: TokenSums,
    pub cost: f64,
    pub sessions: i64,
    pub last_day: i64,
    pub top_source: Option<String>,
    /// Weekly totals for the last 12 weeks of the range.
    pub trend: Vec<f64>,
}

pub fn projects(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    cal: Calendar,
) -> Result<Vec<ProjectRow>> {
    let w = Where::new(f, false, true).and("project_name <> ''", []);
    let mut st = conn.prepare(&format!(
        "SELECT project_name, {TOKEN_SUMS}, sum({}), max(day) FROM {} {} GROUP BY project_name ORDER BY sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h) DESC",
        mode.col(),
        w.from, w.sql
    ))?;
    let mut rows: Vec<ProjectRow> = st
        .query_map(params_from_iter(w.params.clone()), |r| {
            Ok(ProjectRow {
                name: r.get(0)?,
                paths: Vec::new(),
                tokens: TokenSums::from_row(r, 1)?,
                cost: r.get(6)?,
                sessions: 0,
                last_day: r.get(7)?,
                top_source: None,
                trend: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let end = f.to_day.unwrap_or(cal.today);
    let start = bucket_start(end, Granularity::Week, cal.week_starts_monday) - 77;
    let mut st = conn.prepare(&format!(
        "SELECT project_name, day, sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h) FROM {} {} GROUP BY project_name, day",
        w.from, w.sql.clone() + " AND day >= ?"
    ))?;
    let mut p = w.params.clone();
    p.push(int(start));
    let mut trend: std::collections::HashMap<String, Vec<f64>> = std::collections::HashMap::new();
    for r in st.query_map(params_from_iter(p), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, f64>(2)?,
        ))
    })? {
        let (n, d, v) = r?;
        let i = ((bucket_start(d, Granularity::Week, cal.week_starts_monday) - start) / 7) as usize;
        if i < 12 {
            trend.entry(n).or_insert_with(|| vec![0.0; 12])[i] += v;
        }
    }
    let mut st = conn.prepare(&format!(
        "SELECT project_name, source, sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h) AS t FROM {} {} GROUP BY project_name, source ORDER BY t DESC",
        w.from, w.sql
    ))?;
    let mut top: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for r in st.query_map(params_from_iter(w.params.clone()), |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (n, s) = r?;
        top.entry(n).or_insert(s);
    }
    // Sessions with any request in the range (a session that started before the range but went
    // on inside it counts too), and the folders those requests ran in. Tag filters work on
    // whole sessions, so they keep using the session table.
    let (sql, sp) = if f.tags.is_empty() {
        let we = Where::new(f, false, true).and("project_name <> ''", []);
        (
            format!(
                "SELECT project_name, count(DISTINCT source || char(0) || session_id), group_concat(DISTINCT project_path) \
                 FROM usage_event {} GROUP BY project_name",
                we.sql
            ),
            we.params,
        )
    } else {
        let ws = Where::new(f, true, true).and("project_name IS NOT NULL", []);
        (
            format!(
                "SELECT project_name, count(*), group_concat(DISTINCT project_path) FROM session {} GROUP BY project_name",
                ws.sql
            ),
            ws.params,
        )
    };
    let mut st = conn.prepare(&sql)?;
    let mut sess: std::collections::HashMap<String, (i64, Vec<String>)> =
        std::collections::HashMap::new();
    for r in st.query_map(params_from_iter(sp), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })? {
        let (n, c, paths) = r?;
        let paths = paths
            .unwrap_or_default()
            .split(',')
            .filter(|s| !s.is_empty())
            .take(3)
            .map(str::to_string)
            .collect();
        sess.insert(n, (c, paths));
    }
    for r in &mut rows {
        r.trend = trend.remove(&r.name).unwrap_or_else(|| vec![0.0; 12]);
        r.top_source = top.remove(&r.name);
        if let Some((c, p)) = sess.remove(&r.name) {
            r.sessions = c;
            r.paths = p;
        }
    }
    Ok(rows)
}

// ------------------------------------------------------------------------------ active hours

/// A pause longer than this between two requests is not active time (same rule as a session's
/// active time).
pub const ACTIVE_GAP_MS: i64 = 15 * 60_000;

/// Active time of one local day.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ActiveDay {
    pub day: i64,
    /// Time with any tool at work: gaps under 15 minutes between consecutive requests of all
    /// tools together, so parallel sessions are not counted twice.
    pub active_ms: i64,
    /// The same per tool (`(tool, ms)`, longest first); these can add up to more than
    /// `active_ms` when tools ran side by side.
    pub by_source: Vec<(String, i64)>,
    pub sessions: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ActiveHours {
    /// Days with any activity, oldest first.
    pub days: Vec<ActiveDay>,
    pub total_ms: i64,
    /// Average over the days with any activity.
    pub avg_ms: i64,
    pub max_day: Option<i64>,
    pub max_ms: i64,
}

/// Active time per day. The gap before a request is counted on that request's day.
pub fn active_hours(conn: &Connection, f: &Filters) -> Result<ActiveHours> {
    let mut w = Where::new(f, false, true);
    if !f.tags.is_empty() {
        w = w.and(
            &format!(
                "EXISTS (SELECT 1 FROM session_tag st WHERE st.source = usage_event.source \
                 AND st.session_id = usage_event.session_id AND st.tag_id IN ({}))",
                super::tag_list(&f.tags)
            ),
            [],
        );
    }
    // One pass in time order: the gap to the previous request of any tool, and to the
    // previous request of the same tool.
    let sql = format!(
        "SELECT day, source, session_id, ts FROM usage_event {} ORDER BY ts",
        w.sql
    );
    let mut st = conn.prepare(&sql)?;
    let mut q = st.query(params_from_iter(w.params.iter()))?;
    let mut days: BTreeMap<i64, ActiveDay> = BTreeMap::new();
    let mut by_src: BTreeMap<(i64, String), i64> = BTreeMap::new();
    let mut sessions: BTreeSet<(i64, String, String)> = BTreeSet::new();
    let mut last_src: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    let mut last_all: Option<i64> = None;
    while let Some(r) = q.next()? {
        let day: i64 = r.get(0)?;
        let source: String = r.get(1)?;
        let ts: i64 = r.get(3)?;
        let d = days.entry(day).or_insert_with(|| ActiveDay {
            day,
            active_ms: 0,
            by_source: Vec::new(),
            sessions: 0,
        });
        if let Some(prev) = last_all {
            let g = ts - prev;
            if g < ACTIVE_GAP_MS {
                d.active_ms += g;
            }
        }
        last_all = Some(ts);
        match last_src.get_mut(&source) {
            Some(prev) => {
                let g = ts - *prev;
                *prev = ts;
                if g > 0 && g < ACTIVE_GAP_MS {
                    *by_src.entry((day, source.clone())).or_default() += g;
                }
            }
            None => {
                last_src.insert(source.clone(), ts);
            }
        }
        if let Some(id) = r.get::<_, Option<String>>(2)? {
            sessions.insert((day, source, id));
        }
    }
    for (day, _, _) in &sessions {
        if let Some(d) = days.get_mut(day) {
            d.sessions += 1;
        }
    }
    for ((day, source), ms) in by_src {
        if let Some(d) = days.get_mut(&day) {
            d.by_source.push((source, ms));
        }
    }
    let mut out: Vec<ActiveDay> = days.into_values().filter(|d| d.active_ms > 0).collect();
    for d in &mut out {
        d.by_source.sort_by_key(|s| std::cmp::Reverse(s.1));
    }
    let total_ms: i64 = out.iter().map(|d| d.active_ms).sum();
    let max = out.iter().max_by_key(|d| d.active_ms);
    Ok(ActiveHours {
        avg_ms: if out.is_empty() {
            0
        } else {
            total_ms / out.len() as i64
        },
        max_day: max.map(|d| d.day),
        max_ms: max.map_or(0, |d| d.active_ms),
        total_ms,
        days: out,
    })
}
