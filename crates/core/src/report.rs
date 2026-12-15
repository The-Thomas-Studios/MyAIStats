//! Weekly report (F11): the finished week against the week before, built on the day and hour
//! set in Settings, stored in the database, shown in the app and optionally written as Markdown
//! and self-contained HTML files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::Datelike;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::achievements;
use crate::data::project_masks;
use crate::forecast;
use crate::git;
use crate::pricing::PriceBook;
use crate::query::{bucket_start, CostMode, Filters, Granularity};
use crate::savings;
use crate::settings::AppSettings;
use crate::tz::{date_from_day, Bucketer};

mod render;
mod text;

pub use render::{html, markdown};

/// How many missed weeks are built on launch at most.
pub const MAX_CATCH_UP: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReportItem {
    pub id: String,
    pub tokens: i64,
    pub cost: f64,
    pub prev_tokens: i64,
    pub prev_cost: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReportSession {
    pub source: String,
    pub start_ts: i64,
    pub duration_ms: i64,
    pub tokens: i64,
    pub cost: f64,
    pub model: Option<String>,
    pub project: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReportFeature {
    pub repo: String,
    pub pr: Option<i64>,
    pub branch: Option<String>,
    pub cost: f64,
    pub commits: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReportForecast {
    pub month_start: i64,
    pub expected: f64,
    pub low: f64,
    pub high: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WeekReport {
    /// ISO week id, e.g. `2026-W50` (the ISO week of the week's Thursday).
    pub week: String,
    pub from_day: i64,
    pub to_day: i64,
    pub created_at: i64,
    pub cost_mode: CostMode,
    pub tokens: i64,
    pub cost: f64,
    pub sessions: i64,
    pub active_ms: i64,
    pub prev_tokens: i64,
    pub prev_cost: f64,
    pub prev_sessions: i64,
    pub prev_active_ms: i64,
    /// Tokens and cost per day of the week, first day first.
    pub daily_tokens: Vec<i64>,
    pub daily_cost: Vec<f64>,
    pub prev_daily_tokens: Vec<i64>,
    pub tools: Vec<ReportItem>,
    pub models: Vec<ReportItem>,
    pub biggest_session: Option<ReportSession>,
    /// Most expensive PR or branch with commits linked this week (needs the git link).
    pub feature: Option<ReportFeature>,
    /// Estimated possible saving per month (savings analysis of this week).
    pub savings_monthly: Option<f64>,
    /// Month forecast as of the week's last day.
    pub forecast: Option<ReportForecast>,
    /// Achievement ids unlocked during the week.
    pub achievements: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReportSummary {
    pub week: String,
    pub from_day: i64,
    pub to_day: i64,
    pub created_at: i64,
    pub tokens: i64,
    pub cost: f64,
    pub prev_tokens: i64,
    pub prev_cost: f64,
}

/// ISO week id of the week starting on `from` (`YYYY-Www`).
pub fn week_id(from: i64) -> String {
    // The Thursday inside the 7 days decides the ISO year and week.
    let thursday = (from..from + 7)
        .find(|d| (d + 3).rem_euclid(7) == 3)
        .unwrap_or(from);
    let w = date_from_day(thursday).iso_week();
    format!("{:04}-W{:02}", w.year(), w.week())
}

/// Monday-based weekday (0 = Monday … 6 = Sunday).
fn dow(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

/// Local day on which the report of the week ending on `end` is built: the first day on or
/// after the week's last day that falls on the configured weekday.
pub fn trigger_day(end: i64, report_dow: u8) -> i64 {
    let mut d = end;
    while dow(d) != i64::from(report_dow.min(6)) {
        d += 1;
    }
    d
}

/// Weeks (first days) whose report is due at local `today`/`hour` and not stored yet, oldest
/// first, looking at the last [`MAX_CATCH_UP`] due weeks only, and none that ends before
/// `first_data_day`.
pub fn due_weeks(
    s: &AppSettings,
    today: i64,
    hour: u8,
    first_data_day: Option<i64>,
    have: &dyn Fn(&str) -> bool,
) -> Vec<i64> {
    let Some(first) = first_data_day else {
        return Vec::new();
    };
    let monday = s.week_starts_monday;
    let mut start = bucket_start(today, Granularity::Week, monday);
    let mut due = Vec::new();
    // Walk back from the current week until MAX_CATCH_UP due weeks were seen.
    for _ in 0..(MAX_CATCH_UP + 2) {
        let end = start + 6;
        let t = trigger_day(end, s.report_day);
        let is_due = today > t || (today == t && hour >= s.report_hour);
        if is_due {
            if end < first {
                break;
            }
            due.push(start);
            if due.len() == MAX_CATCH_UP {
                break;
            }
        }
        start -= 7;
    }
    due.retain(|&w| !have(&week_id(w)));
    due.reverse();
    due
}

fn sums(conn: &Connection, col: &str, from: i64, to: i64) -> Result<(i64, f64)> {
    Ok(conn.query_row(
        &format!(
            "SELECT COALESCE(sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h), 0),
                    COALESCE(sum({col}), 0)
             FROM daily_rollup WHERE day BETWEEN ?1 AND ?2"
        ),
        params![from, to],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

fn session_sums(conn: &Connection, from: i64, to: i64) -> Result<(i64, i64)> {
    Ok(conn.query_row(
        "SELECT count(*), COALESCE(sum(active_ms), 0) FROM session WHERE start_day BETWEEN ?1 AND ?2",
        params![from, to],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

fn by(
    conn: &Connection,
    dim: &str,
    col: &str,
    from: i64,
    to: i64,
) -> Result<HashMap<String, (i64, f64)>> {
    let mut st = conn.prepare(&format!(
        "SELECT {dim}, sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h), sum({col})
         FROM daily_rollup WHERE day BETWEEN ?1 AND ?2 GROUP BY {dim}"
    ))?;
    let rows = st.query_map(params![from, to], |r| {
        Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?)))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn top(cur: HashMap<String, (i64, f64)>, prev: &HashMap<String, (i64, f64)>) -> Vec<ReportItem> {
    let mut v: Vec<ReportItem> = cur
        .into_iter()
        .filter(|(id, (t, _))| !id.is_empty() && id != "unknown" && *t > 0)
        .map(|(id, (tokens, cost))| {
            let p = prev.get(&id).copied().unwrap_or((0, 0.0));
            ReportItem {
                id,
                tokens,
                cost,
                prev_tokens: p.0,
                prev_cost: p.1,
            }
        })
        .collect();
    v.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.id.cmp(&b.id)));
    v.truncate(5);
    v
}

/// Build the report of the week starting on `from` (local day numbers).
pub fn build(
    conn: &Connection,
    s: &AppSettings,
    prices: &PriceBook,
    b: &Bucketer,
    from: i64,
    now: i64,
) -> Result<WeekReport> {
    let mode = s.cost_mode;
    let col = mode.col();
    let to = from + 6;
    let (pf, pt) = (from - 7, from - 1);
    let (tokens, cost) = sums(conn, col, from, to)?;
    let (prev_tokens, prev_cost) = sums(conn, col, pf, pt)?;
    let (sessions, active_ms) = session_sums(conn, from, to)?;
    let (prev_sessions, prev_active_ms) = session_sums(conn, pf, pt)?;
    let mut daily_tokens = vec![0i64; 7];
    let mut daily_cost = vec![0f64; 7];
    let mut prev_daily_tokens = vec![0i64; 7];
    {
        let mut st = conn.prepare(&format!(
            "SELECT day, sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h), sum({col})
             FROM daily_rollup WHERE day BETWEEN ?1 AND ?2 GROUP BY day"
        ))?;
        let rows = st.query_map(params![pf, to], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, f64>(2)?,
            ))
        })?;
        for row in rows {
            let (d, t, c) = row?;
            if d >= from {
                daily_tokens[(d - from) as usize] = t;
                daily_cost[(d - from) as usize] = c;
            } else {
                prev_daily_tokens[(d - pf) as usize] = t;
            }
        }
    }
    let tools = top(
        by(conn, "source", col, from, to)?,
        &by(conn, "source", col, pf, pt)?,
    );
    let models = top(
        by(conn, "model", col, from, to)?,
        &by(conn, "model", col, pf, pt)?,
    );

    let masks = if s.export_hide_projects {
        Some(project_masks(conn)?)
    } else {
        None
    };
    let mask = |name: Option<String>| -> Option<String> {
        match (&masks, name) {
            (Some(m), Some(n)) => Some(m.get(&n).cloned().unwrap_or_else(|| "Project ?".into())),
            (_, n) => n,
        }
    };
    let biggest_session = conn
        .query_row(
            &format!(
                "SELECT source, start_ts, duration_ms, total_tokens, {col}, main_model, project_name
                 FROM session WHERE start_day BETWEEN ?1 AND ?2
                 ORDER BY total_tokens DESC, start_ts LIMIT 1"
            ),
            params![from, to],
            |r| {
                Ok(ReportSession {
                    source: r.get(0)?,
                    start_ts: r.get(1)?,
                    duration_ms: r.get(2)?,
                    tokens: r.get(3)?,
                    cost: r.get(4)?,
                    model: r.get(5)?,
                    project: r.get(6)?,
                })
            },
        )
        .optional()?
        .map(|mut x| {
            x.project = mask(x.project.take());
            x
        });

    let week = Filters {
        from_day: Some(from),
        to_day: Some(to),
        ..Default::default()
    };
    let feature = if s.git_link {
        git::code_stats(conn, &week, mode)?
            .features
            .into_iter()
            .next()
            .map(|f| ReportFeature {
                repo: mask(Some(f.repo.clone())).unwrap_or(f.repo),
                pr: f.pr,
                branch: if masks.is_some() { None } else { f.branch },
                cost: f.cost,
                commits: f.commits,
            })
    } else {
        None
    };
    let savings_monthly = if tokens > 0 {
        let sv = savings::savings(conn, &week, prices, s, to)?;
        let m: f64 = sv.recommendations.iter().map(|r| r.monthly).sum();
        Some(m)
    } else {
        None
    };
    let forecast = forecast::month_forecast(conn, mode, to, 1.0, None)?.map(|f| ReportForecast {
        month_start: f.month_start,
        expected: f.cost.expected,
        low: f.cost.low,
        high: f.cost.high,
    });
    let (lo, hi) = (b.day_start_ms(from), b.day_start_ms(to + 1));
    let achievements = achievements::list(conn, s, b)?
        .into_iter()
        .filter(|a| a.unlocked_at.is_some_and(|t| t >= lo && t < hi))
        .map(|a| a.id)
        .collect();

    Ok(WeekReport {
        week: week_id(from),
        from_day: from,
        to_day: to,
        created_at: now,
        cost_mode: mode,
        tokens,
        cost,
        sessions,
        active_ms,
        prev_tokens,
        prev_cost,
        prev_sessions,
        prev_active_ms,
        daily_tokens,
        daily_cost,
        prev_daily_tokens,
        tools,
        models,
        biggest_session,
        feature,
        savings_monthly,
        forecast,
        achievements,
    })
}

// ------------------------------------------------------------------------------- storage

pub fn store(conn: &Connection, r: &WeekReport) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO weekly_report (week, from_day, to_day, created_at, data) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![r.week, r.from_day, r.to_day, r.created_at, serde_json::to_string(r)?],
    )?;
    Ok(())
}

pub fn has(conn: &Connection, week: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM weekly_report WHERE week = ?1",
            [week],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub fn get(conn: &Connection, week: &str) -> Result<Option<WeekReport>> {
    let data: Option<String> = conn
        .query_row(
            "SELECT data FROM weekly_report WHERE week = ?1",
            [week],
            |r| r.get(0),
        )
        .optional()?;
    data.map(|d| serde_json::from_str(&d).context("stored report"))
        .transpose()
}

pub fn list(conn: &Connection) -> Result<Vec<ReportSummary>> {
    let mut st = conn.prepare("SELECT data FROM weekly_report ORDER BY from_day DESC")?;
    let rows = st.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for d in rows {
        let r: WeekReport = match serde_json::from_str(&d?) {
            Ok(r) => r,
            Err(_) => continue,
        };
        out.push(ReportSummary {
            week: r.week,
            from_day: r.from_day,
            to_day: r.to_day,
            created_at: r.created_at,
            tokens: r.tokens,
            cost: r.cost,
            prev_tokens: r.prev_tokens,
            prev_cost: r.prev_cost,
        });
    }
    Ok(out)
}

/// File names for a report: `MyAIStats-week-YYYY-Www.md` and `.html`.
pub fn file_names(week: &str) -> (String, String) {
    (
        format!("MyAIStats-week-{week}.md"),
        format!("MyAIStats-week-{week}.html"),
    )
}

/// Write the Markdown and HTML files of `r` into `dir` in `lang`; returns both paths.
pub fn write_files(
    r: &WeekReport,
    s: &AppSettings,
    lang: &str,
    dir: &Path,
) -> Result<(PathBuf, PathBuf)> {
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let (md, ht) = file_names(&r.week);
    let (pm, ph) = (dir.join(md), dir.join(ht));
    crate::statusline::write_atomic(&pm, markdown(r, s, lang).as_bytes())?;
    crate::statusline::write_atomic(&ph, html(r, s, lang).as_bytes())?;
    Ok((pm, ph))
}

/// Build and store every due report (see [`due_weeks`]); writes files when a folder is set.
/// Returns the weeks built, oldest first.
pub fn catch_up(
    conn: &Connection,
    s: &AppSettings,
    prices: &PriceBook,
    b: &Bucketer,
    now: i64,
) -> Result<Vec<String>> {
    if !s.weekly_report {
        return Ok(Vec::new());
    }
    let (today, hour, _) = b.bucket(now);
    let first: Option<i64> =
        conn.query_row("SELECT min(day) FROM daily_rollup", [], |r| r.get(0))?;
    let have = |w: &str| has(conn, w).unwrap_or(true);
    let mut built = Vec::new();
    for from in due_weeks(s, today, hour as u8, first, &have) {
        let r = build(conn, s, prices, b, from, now)?;
        store(conn, &r)?;
        if !s.report_folder.trim().is_empty() {
            // A missing or read-only folder must not stop the report itself.
            if let Err(e) = write_files(&r, s, s.lang(), Path::new(s.report_folder.trim())) {
                tracing::warn!("weekly report files: {e:#}");
            }
        }
        built.push(r.week);
    }
    Ok(built)
}

/// Reports created in the last two days, newest first (for the notification).
pub fn recent(conn: &Connection, now: i64) -> Result<Vec<WeekReport>> {
    let mut st = conn
        .prepare("SELECT data FROM weekly_report WHERE created_at >= ?1 ORDER BY from_day DESC")?;
    let rows = st.query_map([now - 2 * 86_400_000], |r| r.get::<_, String>(0))?;
    Ok(rows
        .filter_map(|d| d.ok().and_then(|d| serde_json::from_str(&d).ok()))
        .collect())
}

/// Localised one-line summary used by the notification.
pub fn summary_line(r: &WeekReport, s: &AppSettings, lang: &str) -> String {
    render::summary_line(r, s, lang)
}

/// Title of the report notification.
pub fn title(r: &WeekReport, lang: &str) -> String {
    text::tr(lang, "title", &[("week", &r.week)])
}

#[cfg(test)]
mod tests;
