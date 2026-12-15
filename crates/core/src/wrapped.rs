//! Wrapped: a month or a year of usage summarised for the animated share cards.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{bail, Result};
use chrono::{Datelike, NaiveDate};
use rusqlite::{params, Connection};
use serde::Serialize;
use ts_rs::TS;

use crate::achievements;
use crate::query::streaks;
use crate::settings::AppSettings;
use crate::tz::{date_from_day, day_number, Bucketer};

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WrappedItem {
    pub id: String,
    pub tokens: i64,
    pub cost: f64,
    /// Share of the period's tokens, 0..1.
    pub share: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WrappedDay {
    pub day: i64,
    pub tokens: i64,
    pub cost: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WrappedSession {
    pub source: String,
    pub start_ts: i64,
    pub duration_ms: i64,
    pub tokens: i64,
    pub cost: f64,
    pub model: Option<String>,
    pub project_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WrappedShift {
    /// Top model (by tokens) in the first half of the period.
    pub from: String,
    /// Top model in the second half.
    pub to: String,
    /// Share of `to` in the first and second half.
    pub to_share_before: f64,
    pub to_share_after: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WrappedAchievement {
    pub id: String,
    pub unlocked_at: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Wrapped {
    /// `"month"` or `"year"`.
    pub period: String,
    pub year: i32,
    /// 1-12 for a month, `None` for a year.
    pub month: Option<u32>,
    pub from_day: i64,
    pub to_day: i64,
    pub tokens: i64,
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    /// API-equivalent cost (USD).
    pub cost_api: f64,
    /// Subscription fees for the months of the period up to today (USD); `None` when no
    /// subscription with a known USD price covers the period.
    pub paid: Option<f64>,
    pub events: i64,
    pub sessions: i64,
    pub active_days: i64,
    pub tools: Vec<WrappedItem>,
    pub models: Vec<WrappedItem>,
    pub projects: Vec<WrappedItem>,
    pub busiest_day: Option<WrappedDay>,
    /// Tokens per local hour of day.
    pub hours: Vec<i64>,
    /// Tokens per weekday, Monday first.
    pub weekdays: Vec<i64>,
    pub longest_streak: i64,
    pub streak_from: Option<i64>,
    pub streak_to: Option<i64>,
    pub biggest_session: Option<WrappedSession>,
    pub shift: Option<WrappedShift>,
    pub achievements: Vec<WrappedAchievement>,
    /// Tokens per day (month) or per month (year), in order; index 0 = first day / January.
    pub series: Vec<i64>,
    /// Tokens of the period just before, for the growth line.
    pub prev_tokens: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WrappedPeriods {
    /// Years with data, newest first.
    pub years: Vec<i32>,
    /// `YYYY-MM` months with data, newest first.
    pub months: Vec<String>,
}

const TOP: usize = 5;

/// First and last day of a month or a year.
pub fn bounds(year: i32, month: Option<u32>) -> Result<(i64, i64)> {
    let (from, next) = match month {
        Some(m) => {
            let Some(from) = NaiveDate::from_ymd_opt(year, m, 1) else {
                bail!("invalid month {year}-{m}");
            };
            let next = if m == 12 {
                NaiveDate::from_ymd_opt(year + 1, 1, 1)
            } else {
                NaiveDate::from_ymd_opt(year, m + 1, 1)
            };
            (from, next)
        }
        None => {
            let Some(from) = NaiveDate::from_ymd_opt(year, 1, 1) else {
                bail!("invalid year {year}");
            };
            (from, NaiveDate::from_ymd_opt(year + 1, 1, 1))
        }
    };
    let Some(next) = next else {
        bail!("invalid period");
    };
    Ok((day_number(from), day_number(next) - 1))
}

pub fn periods(conn: &Connection) -> Result<WrappedPeriods> {
    let mut st = conn.prepare("SELECT DISTINCT day FROM daily_rollup ORDER BY day DESC")?;
    let days = st.query_map([], |r| r.get::<_, i64>(0))?;
    let mut years: Vec<i32> = Vec::new();
    let mut months: Vec<String> = Vec::new();
    for d in days {
        let date = date_from_day(d?);
        if years.last() != Some(&date.year()) {
            years.push(date.year());
        }
        let ym = format!("{:04}-{:02}", date.year(), date.month());
        if months.last() != Some(&ym) {
            months.push(ym);
        }
    }
    Ok(WrappedPeriods { years, months })
}

fn ranked(map: HashMap<String, (i64, f64)>, total: i64) -> Vec<WrappedItem> {
    let mut v: Vec<WrappedItem> = map
        .into_iter()
        .filter(|(id, _)| !id.is_empty())
        .map(|(id, (tokens, cost))| WrappedItem {
            share: if total > 0 {
                tokens as f64 / total as f64
            } else {
                0.0
            },
            id,
            tokens,
            cost,
        })
        .collect();
    v.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.id.cmp(&b.id)));
    v.truncate(TOP);
    v
}

fn top_of(m: &HashMap<String, i64>) -> Option<(&String, i64)> {
    m.iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(k, v)| (k, *v))
}

/// Build the Wrapped summary for a month (`month = Some(1..=12)`) or a year.
pub fn build(
    conn: &Connection,
    s: &AppSettings,
    b: &Bucketer,
    today: i64,
    year: i32,
    month: Option<u32>,
) -> Result<Wrapped> {
    let (from, to) = bounds(year, month)?;
    let mid = from + (to - from + 1) / 2;
    let mut tools: HashMap<String, (i64, f64)> = HashMap::new();
    let mut models: HashMap<String, (i64, f64)> = HashMap::new();
    let mut projects: HashMap<String, (i64, f64)> = HashMap::new();
    let mut halves: [HashMap<String, i64>; 2] = Default::default();
    let mut days: BTreeMap<i64, (i64, f64)> = BTreeMap::new();
    let mut hours = vec![0i64; 24];
    let mut weekdays = vec![0i64; 7];
    let slots = match month {
        Some(_) => (to - from + 1) as usize,
        None => 12,
    };
    let mut series = vec![0i64; slots];
    let (mut tokens, mut input, mut output, mut cache_read, mut cost, mut events) =
        (0i64, 0i64, 0i64, 0i64, 0f64, 0i64);
    {
        let mut st = conn.prepare(
            "SELECT day, hour, dow, source, model, project_name,
                    input + output + reasoning + cache_read + cache_write_5m + cache_write_1h,
                    input, output + reasoning, cache_read, cost_api, events
             FROM daily_rollup WHERE day BETWEEN ?1 AND ?2",
        )?;
        let mut rows = st.query(params![from, to])?;
        while let Some(r) = rows.next()? {
            let day: i64 = r.get(0)?;
            let hour: i64 = r.get(1)?;
            let dow: i64 = r.get(2)?;
            let t: i64 = r.get(6)?;
            let c: f64 = r.get(10)?;
            tokens += t;
            input += r.get::<_, i64>(7)?;
            output += r.get::<_, i64>(8)?;
            cache_read += r.get::<_, i64>(9)?;
            cost += c;
            events += r.get::<_, i64>(11)?;
            let source: String = r.get(3)?;
            let model: String = r.get(4)?;
            let project: String = r.get(5)?;
            for (map, key) in [
                (&mut tools, source),
                (&mut models, model.clone()),
                (&mut projects, project),
            ] {
                let e = map.entry(key).or_default();
                e.0 += t;
                e.1 += c;
            }
            if !model.is_empty() && model != "unknown" {
                *halves[usize::from(day >= mid)].entry(model).or_default() += t;
            }
            let d = days.entry(day).or_default();
            d.0 += t;
            d.1 += c;
            // Imported aggregates have no hour (-1).
            if hour >= 0 {
                hours[hour.min(23) as usize] += t;
            }
            weekdays[dow.clamp(0, 6) as usize] += t;
            let slot = match month {
                Some(_) => (day - from) as usize,
                None => date_from_day(day).month0() as usize,
            };
            series[slot.min(slots - 1)] += t;
        }
    }
    projects.remove("unknown");
    models.remove("unknown");
    days.retain(|_, d| d.0 > 0 || d.1 > 0.0);

    let busiest_day = days
        .iter()
        .max_by(|a, b| a.1 .0.cmp(&b.1 .0).then_with(|| b.0.cmp(a.0)))
        .map(|(&day, &(tokens, cost))| WrappedDay { day, tokens, cost });
    let active: BTreeSet<i64> = days.keys().copied().collect();
    let st = streaks(&active, to);

    let shift = match (top_of(&halves[0]), top_of(&halves[1])) {
        (Some((a, _)), Some((bm, b_tokens))) if a != bm => {
            let sum = |m: &HashMap<String, i64>| m.values().sum::<i64>().max(1) as f64;
            Some(WrappedShift {
                from: a.clone(),
                to: bm.clone(),
                to_share_before: halves[0].get(bm).copied().unwrap_or(0) as f64 / sum(&halves[0]),
                to_share_after: b_tokens as f64 / sum(&halves[1]),
            })
        }
        _ => None,
    };

    let (sessions, biggest_session) = {
        let sessions: i64 = conn.query_row(
            "SELECT count(*) FROM session WHERE start_day BETWEEN ?1 AND ?2",
            params![from, to],
            |r| r.get(0),
        )?;
        let mut st = conn.prepare(
            "SELECT source, start_ts, duration_ms, total_tokens, cost_api, main_model, project_name
             FROM session WHERE start_day BETWEEN ?1 AND ?2
             ORDER BY total_tokens DESC, start_ts LIMIT 1",
        )?;
        let mut rows = st.query(params![from, to])?;
        let big = match rows.next()? {
            Some(r) => Some(WrappedSession {
                source: r.get(0)?,
                start_ts: r.get(1)?,
                duration_ms: r.get(2)?,
                tokens: r.get(3)?,
                cost: r.get(4)?,
                model: r.get(5)?,
                project_name: r.get(6)?,
            }),
            None => None,
        };
        (sessions, big)
    };

    // Subscription fees for each month of the period that has started (up to today).
    let subs = achievements::paid_by_month(conn, s)?;
    let paid = if subs.is_empty() {
        None
    } else {
        let mut sum = 0.0;
        let mut any = false;
        let first = date_from_day(from);
        let last = date_from_day(to.min(today));
        let mut m = NaiveDate::from_ymd_opt(first.year(), first.month(), 1).unwrap();
        while m <= last {
            let next = if m.month() == 12 {
                NaiveDate::from_ymd_opt(m.year() + 1, 1, 1)
            } else {
                NaiveDate::from_ymd_opt(m.year(), m.month() + 1, 1)
            }
            .unwrap();
            let end = next.pred_opt().unwrap();
            for (_, start, stop, usd) in &subs {
                if *start <= end && stop.is_none_or(|x| x >= m) {
                    sum += usd;
                    any = true;
                }
            }
            m = next;
        }
        any.then_some(sum)
    };

    // Computed, not only stored, so a period is complete even before the first sync.
    let (lo, hi) = (b.day_start_ms(from), b.day_start_ms(to + 1));
    let mut achievements: Vec<WrappedAchievement> = achievements::list(conn, s, b)?
        .into_iter()
        .filter_map(|a| {
            a.unlocked_at
                .filter(|&t| t >= lo && t < hi)
                .map(|unlocked_at| WrappedAchievement {
                    id: a.id,
                    unlocked_at,
                })
        })
        .collect();
    achievements.sort_by(|a, b| {
        a.unlocked_at
            .cmp(&b.unlocked_at)
            .then_with(|| a.id.cmp(&b.id))
    });

    let (pf, pt) = match month {
        Some(1) => bounds(year - 1, Some(12))?,
        Some(m) => bounds(year, Some(m - 1))?,
        None => bounds(year - 1, None)?,
    };
    let prev_tokens: i64 = conn.query_row(
        "SELECT coalesce(sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h), 0)
         FROM daily_rollup WHERE day BETWEEN ?1 AND ?2",
        params![pf, pt],
        |r| r.get(0),
    )?;

    Ok(Wrapped {
        period: if month.is_some() { "month" } else { "year" }.into(),
        year,
        month,
        from_day: from,
        to_day: to,
        tokens,
        input,
        output,
        cache_read,
        cost_api: cost,
        paid,
        events,
        sessions,
        active_days: active.len() as i64,
        tools: ranked(tools, tokens),
        models: ranked(models, tokens),
        projects: ranked(projects, tokens),
        busiest_day,
        hours,
        weekdays,
        longest_streak: st.longest,
        streak_from: st.longest_from,
        streak_to: st.longest_to,
        biggest_session,
        shift,
        achievements,
        series,
        prev_tokens,
    })
}

#[cfg(test)]
mod tests;
