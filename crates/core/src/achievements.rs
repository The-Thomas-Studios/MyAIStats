//! Achievements. Every badge is computed from the hourly rollups and the session table, so
//! they are retroactive: a fresh install unlocks everything the history already earned, each
//! with the day it was first earned. Unlock times are kept in `achievement` once seen, so a badge
//! stays unlocked even if the data behind it is deleted later.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde::Serialize;
use ts_rs::TS;

use crate::settings::AppSettings;
use crate::tz::{date_from_day, day_number, Bucketer};
use chrono::{Datelike, NaiveDate};

/// Kind of threshold, for grouping on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AchievementGroup {
    Milestones,
    Spend,
    Habits,
    Variety,
    Skill,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Achievement {
    pub id: String,
    pub group: AchievementGroup,
    /// UTC ms of the moment it was earned (start of the local day for daily badges).
    pub unlocked_at: Option<i64>,
    /// 0..1 towards the target.
    pub progress: f64,
    pub value: f64,
    pub target: f64,
}

/// (id, group, target)
pub const DEFS: [(&str, AchievementGroup, f64); 24] = {
    use AchievementGroup::*;
    [
        ("first_session", Milestones, 1.0),
        ("sessions_100", Milestones, 100.0),
        ("sessions_1000", Milestones, 1000.0),
        ("tokens_1m", Milestones, 1e6),
        ("tokens_10m", Milestones, 1e7),
        ("tokens_100m", Milestones, 1e8),
        ("tokens_1b", Milestones, 1e9),
        ("cost_100", Spend, 100.0),
        ("cost_1k", Spend, 1_000.0),
        ("cost_10k", Spend, 10_000.0),
        ("big_day", Spend, 100.0),
        ("subscription_crusher", Spend, 10.0),
        ("streak_7", Habits, 7.0),
        ("streak_30", Habits, 30.0),
        ("streak_100", Habits, 100.0),
        ("night_coder", Habits, 10.0),
        ("early_bird", Habits, 10.0),
        ("weekend_warrior", Habits, 20.0),
        ("comeback", Habits, 1.0),
        ("polyglot", Variety, 5.0),
        ("model_collector", Variety, 10.0),
        ("explorer", Variety, 10.0),
        ("marathon", Skill, 1.0),
        ("cache_master", Skill, 0.8),
    ]
};

/// Hours counted as night (00:00–04:59) and as an early start (05:00–07:59).
const NIGHT_END: usize = 5;
const EARLY: std::ops::RangeInclusive<usize> = 5..=7;
const MARATHON_MS: i64 = 4 * 3_600_000;
const CACHE_MIN_PROMPT: f64 = 1e6;
const COMEBACK_GAP: i64 = 30;

#[derive(Default)]
struct Day {
    tokens: f64,
    cost: f64,
    by_hour: [f64; 24],
    dow: i64,
    prompt: f64,
    cache_read: f64,
}

/// Running state while walking the days in order.
struct Walk {
    value: HashMap<&'static str, f64>,
    unlocked: HashMap<&'static str, i64>,
}

impl Walk {
    fn set(&mut self, id: &'static str, value: f64, at: i64) {
        let target = target_of(id);
        let v = self.value.entry(id).or_insert(0.0);
        if value > *v {
            *v = value;
        }
        if value >= target - 1e-9 {
            self.unlocked.entry(id).or_insert(at);
        }
    }
}

fn target_of(id: &str) -> f64 {
    DEFS.iter().find(|d| d.0 == id).map_or(1.0, |d| d.2)
}

/// A subscription: tool, first and last covered day, monthly-equivalent price in USD.
pub(crate) type PaidPlan = (String, NaiveDate, Option<NaiveDate>, f64);

/// Monthly subscription price in USD for `ym`, per tool.
pub(crate) fn paid_by_month(conn: &Connection, s: &AppSettings) -> Result<Vec<PaidPlan>> {
    let mut st = conn
        .prepare("SELECT tool, monthly_price / max(period_months, 1), currency, start_date, end_date FROM subscription")?;
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, f64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
        ))
    })?;
    let parse = |d: &Option<String>| {
        d.as_deref()
            .and_then(|x| NaiveDate::parse_from_str(x, "%Y-%m-%d").ok())
    };
    let mut out = Vec::new();
    for r in rows {
        let (tool, price, cur, from, to) = r?;
        let usd = if cur.eq_ignore_ascii_case("USD") {
            price
        } else if cur.eq_ignore_ascii_case(&s.currency) && s.currency_rate > 0.0 {
            price / s.currency_rate
        } else {
            continue; // unknown rate: never guess
        };
        if usd <= 0.0 {
            continue;
        }
        let from = parse(&from).unwrap_or(NaiveDate::MIN);
        out.push((tool, from, parse(&to), usd));
    }
    Ok(out)
}

/// Compute every achievement from the data (ignores what is stored).
pub fn compute(conn: &Connection, s: &AppSettings, b: &Bucketer) -> Result<Vec<Achievement>> {
    let mut days: BTreeMap<i64, Day> = BTreeMap::new();
    let mut first_seen: [HashMap<String, i64>; 3] = Default::default(); // sources, models, projects
    let mut month_tool: HashMap<(i32, u32, String), f64> = HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT day, hour, dow, source, model, project_name,
                    input + output + reasoning + cache_read + cache_write_5m + cache_write_1h,
                    input + cache_read + cache_write_5m + cache_write_1h, cache_read, cost_api
             FROM daily_rollup",
        )?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let day: i64 = r.get(0)?;
            let hour: i64 = r.get(1)?;
            let tokens: f64 = r.get::<_, i64>(6)? as f64;
            let cost: f64 = r.get(9)?;
            let d = days.entry(day).or_default();
            d.dow = r.get(2)?;
            d.tokens += tokens;
            d.cost += cost;
            // Imported aggregates have no hour (-1).
            if hour >= 0 {
                d.by_hour[hour.min(23) as usize] += tokens;
            }
            d.prompt += r.get::<_, i64>(7)? as f64;
            d.cache_read += r.get::<_, i64>(8)? as f64;
            for (i, col) in [3usize, 4, 5].into_iter().enumerate() {
                let name: String = r.get(col)?;
                if name.is_empty() || name == "unknown" {
                    continue;
                }
                let e = first_seen[i].entry(name).or_insert(day);
                *e = (*e).min(day);
            }
            let source: String = r.get(3)?;
            let date = date_from_day(day);
            *month_tool
                .entry((date.year(), date.month(), source))
                .or_default() += cost;
        }
    }
    // Only days with any usage count as active.
    days.retain(|_, d| d.tokens > 0.0 || d.cost > 0.0);

    let mut w = Walk {
        value: HashMap::new(),
        unlocked: HashMap::new(),
    };
    let (mut tokens, mut cost, mut prompt, mut cache) = (0.0, 0.0, 0.0, 0.0);
    let (mut streak, mut prev): (i64, Option<i64>) = (0, None);
    let (mut nights, mut earlies, mut weekends) = (0.0, 0.0, 0.0);
    for (&day, d) in &days {
        let at = b.day_start_ms(day);
        tokens += d.tokens;
        cost += d.cost;
        prompt += d.prompt;
        cache += d.cache_read;
        for id in ["tokens_1m", "tokens_10m", "tokens_100m", "tokens_1b"] {
            w.set(id, tokens, at);
        }
        for id in ["cost_100", "cost_1k", "cost_10k"] {
            w.set(id, cost, at);
        }
        w.set("big_day", d.cost, at);
        streak = if prev == Some(day - 1) { streak + 1 } else { 1 };
        for id in ["streak_7", "streak_30", "streak_100"] {
            w.set(id, streak as f64, at);
        }
        if let Some(p) = prev {
            if day - p > COMEBACK_GAP {
                w.set("comeback", 1.0, at);
            }
        }
        prev = Some(day);
        let night: f64 = d.by_hour[..NIGHT_END].iter().sum();
        if d.tokens > 0.0 && night * 2.0 > d.tokens {
            nights += 1.0;
        }
        w.set("night_coder", nights, at);
        if let Some(first) = d.by_hour.iter().position(|&t| t > 0.0) {
            if EARLY.contains(&first) {
                earlies += 1.0;
            }
        }
        w.set("early_bird", earlies, at);
        if d.dow >= 5 {
            weekends += 1.0;
        }
        w.set("weekend_warrior", weekends, at);
        if prompt >= CACHE_MIN_PROMPT {
            w.set("cache_master", cache / prompt, at);
        } else {
            let v = w.value.entry("cache_master").or_insert(0.0);
            *v = v.max(0.0);
        }
        for (i, id) in ["polyglot", "model_collector", "explorer"]
            .into_iter()
            .enumerate()
        {
            let n = first_seen[i].values().filter(|&&f| f <= day).count() as f64;
            w.set(id, n, at);
        }
    }

    // Sessions: counts and the first marathon.
    {
        let mut st = conn.prepare("SELECT start_ts, duration_ms FROM session ORDER BY start_ts")?;
        let mut rows = st.query([])?;
        let mut n = 0.0;
        let mut longest = 0i64;
        while let Some(r) = rows.next()? {
            let (start, dur): (i64, i64) = (r.get(0)?, r.get(1)?);
            n += 1.0;
            for id in ["first_session", "sessions_100", "sessions_1000"] {
                w.set(id, n, start);
            }
            longest = longest.max(dur);
            if dur > MARATHON_MS {
                w.set("marathon", 1.0, start + dur);
            }
        }
        w.value
            .entry("marathon")
            .or_insert(longest as f64 / MARATHON_MS as f64);
    }

    // Subscription crusher: a calendar month where one tool's API-equivalent cost is at least
    // ten times what its subscription cost that month.
    let subs = paid_by_month(conn, s)?;
    let mut months: Vec<_> = month_tool.into_iter().collect();
    months.sort_by_key(|m| (m.0 .0, m.0 .1));
    for ((y, m, tool), c) in months {
        let start = NaiveDate::from_ymd_opt(y, m, 1).unwrap();
        let end = if m == 12 {
            NaiveDate::from_ymd_opt(y + 1, 1, 1)
        } else {
            NaiveDate::from_ymd_opt(y, m + 1, 1)
        }
        .unwrap()
        .pred_opt()
        .unwrap();
        let paid: f64 = subs
            .iter()
            .filter(|(t, from, to, _)| {
                *t == tool && *from <= end && to.is_none_or(|to| to >= start)
            })
            .map(|x| x.3)
            .sum();
        if paid > 0.0 {
            let at = b.day_start_ms(day_number(end));
            w.set("subscription_crusher", c / paid, at);
        }
    }

    Ok(DEFS
        .iter()
        .map(|&(id, group, target)| {
            let value = w.value.get(id).copied().unwrap_or(0.0);
            let unlocked_at = w.unlocked.get(id).copied();
            Achievement {
                id: id.to_string(),
                group,
                unlocked_at,
                progress: if unlocked_at.is_some() {
                    1.0
                } else {
                    (value / target).clamp(0.0, 1.0)
                },
                value,
                target,
            }
        })
        .collect())
}

/// Stored unlock times win over computed ones: a badge never locks again.
fn stored(conn: &Connection) -> Result<HashMap<String, i64>> {
    let mut st =
        conn.prepare("SELECT id, unlocked_at FROM achievement WHERE unlocked_at IS NOT NULL")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every achievement with its stored or computed state.
pub fn list(conn: &Connection, s: &AppSettings, b: &Bucketer) -> Result<Vec<Achievement>> {
    let kept = stored(conn)?;
    let mut all = compute(conn, s, b)?;
    for a in &mut all {
        if let Some(&at) = kept.get(&a.id) {
            a.unlocked_at = Some(a.unlocked_at.map_or(at, |c| c.min(at)));
            a.progress = 1.0;
        }
    }
    Ok(all)
}

/// Store newly unlocked achievements; returns their ids.
pub fn sync(tx: &Transaction, s: &AppSettings, b: &Bucketer) -> Result<Vec<String>> {
    let kept = stored(tx)?;
    let mut new = Vec::new();
    for a in compute(tx, s, b)? {
        if let Some(at) = a.unlocked_at {
            if !kept.contains_key(&a.id) {
                tx.execute(
                    "INSERT INTO achievement(id, unlocked_at, progress) VALUES(?1, ?2, 1)
                     ON CONFLICT(id) DO UPDATE SET unlocked_at = excluded.unlocked_at, progress = 1",
                    rusqlite::params![a.id, at],
                )?;
                new.push(a.id);
            }
        } else {
            tx.execute(
                "INSERT INTO achievement(id, progress) VALUES(?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET progress = excluded.progress",
                rusqlite::params![a.id, a.progress],
            )?;
        }
    }
    Ok(new)
}

/// Achievements unlocked in `[from, to)` (UTC ms), oldest first.
pub fn unlocked_between(conn: &Connection, from: i64, to: i64) -> Result<Vec<(String, i64)>> {
    let mut st = conn.prepare(
        "SELECT id, unlocked_at FROM achievement WHERE unlocked_at >= ?1 AND unlocked_at < ?2 ORDER BY unlocked_at, id",
    )?;
    let rows = st.query_map([from, to], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Unlock time of one achievement, if stored.
pub fn unlocked_at(conn: &Connection, id: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT unlocked_at FROM achievement WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .flatten())
}

/// Ids that exist (for validating input and tests).
pub fn ids() -> HashSet<&'static str> {
    DEFS.iter().map(|d| d.0).collect()
}

#[cfg(test)]
mod tests;
