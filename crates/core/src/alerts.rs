//! Desktop notifications and tray lines.
//!
//! `evaluate` turns the current state (limits, budgets, anomalies, context flags) into
//! notifications. Each notification has a stable key; a key is sent at most once
//! (`notification_log`). During quiet hours nothing is sent and nothing is marked, so a
//! condition that still holds afterwards is reported then.

use std::collections::HashMap;

use anyhow::Result;
use chrono::{TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::anomaly;
use crate::context::{self, ContextReport};
use crate::forecast::{self, LimitForecast};
use crate::i18n::{self, t};
use crate::pricing::PriceBook;
use crate::query::{self, BudgetKind, BudgetPeriod, LimitWindow};
use crate::settings::AppSettings;
use crate::tz::Bucketer;

const HOUR: i64 = 3_600_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Notice {
    /// Dedup key, e.g. `limit:claude_code:5h:1765000000000:warn`.
    pub key: String,
    /// `limit`, `reset`, `budget`, `anomaly` or `context`.
    pub kind: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrayInfo {
    /// Tooltip / first line: today's tokens and cost.
    pub today: String,
    /// One line per limit window, e.g. `Claude 5h: 62% · at this pace 100% at 16:40`.
    pub limits: Vec<String>,
}

/// Everything `evaluate` and `tray` need.
pub struct Ctx<'a> {
    pub settings: &'a AppSettings,
    pub prices: &'a PriceBook,
    pub bucketer: &'a Bucketer,
    pub now: i64,
}

impl Ctx<'_> {
    fn lang(&self) -> &str {
        self.settings.lang()
    }

    fn money(&self, usd: f64) -> String {
        i18n::money(
            self.lang(),
            &self.settings.currency,
            self.settings.currency_rate,
            usd,
        )
    }

    fn today(&self) -> i64 {
        self.bucketer.today(self.now)
    }

    fn day_fraction(&self) -> f64 {
        let start = self.bucketer.day_start_ms(self.today());
        ((self.now - start) as f64 / (24 * HOUR) as f64).clamp(0.0, 1.0)
    }

    /// Local `HH:MM`, with the date in front when it is not today.
    fn clock(&self, ts: i64) -> String {
        let Some(dt) = Utc.timestamp_millis_opt(ts).single() else {
            return String::new();
        };
        let local = dt.with_timezone(&self.bucketer.tz);
        let time = local.format("%H:%M").to_string();
        if self.bucketer.today(ts) == self.today() {
            time
        } else if self.lang() == "en" {
            format!("{} {time}", local.format("%b %-d"))
        } else {
            format!("{} {time}", local.format("%d.%m"))
        }
    }
}

fn pct(lang: &str, v: f64) -> String {
    let _ = lang;
    format!("{}", v.round() as i64)
}

/// Was `key` already sent?
pub fn was_sent(conn: &Connection, key: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM notification_log WHERE key = ?1",
            [key],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub fn mark_sent(conn: &Connection, key: &str, now: i64) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO notification_log(key, sent_at) VALUES(?1, ?2)",
        params![key, now],
    )?;
    Ok(())
}

/// Forget keys older than 60 days.
pub fn prune(conn: &Connection, now: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM notification_log WHERE sent_at < ?1",
        [now - 60 * 24 * HOUR],
    )?;
    Ok(())
}

fn project_of(conn: &Connection, source: &str, session_id: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT project_name FROM session WHERE source = ?1 AND session_id = ?2",
            params![source, session_id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

fn limit_notices(conn: &Connection, c: &Ctx, out: &mut Vec<Notice>) -> Result<()> {
    let s = c.settings;
    let lang = c.lang();
    if s.notify_limits {
        for w in query::limits(conn, c.now)? {
            let Some(used) = w.used_percent else { continue };
            if used < s.limit_threshold {
                continue;
            }
            // One warning and one "limit reached" per window cycle.
            let cycle = w.resets_at.unwrap_or(c.today());
            let full = used >= 100.0;
            let level = if full { "full" } else { "warn" };
            let tool = i18n::tool_name(&w.tool);
            let window = i18n::window_name(lang, &w.window);
            let reset = w
                .resets_at
                .map(|r| t(lang, "reset_at", &[("time", &c.clock(r))]))
                .unwrap_or_default();
            let p = pct(lang, used);
            let title = if full {
                t(
                    lang,
                    "limit_full_title",
                    &[("tool", &tool), ("window", &window)],
                )
            } else {
                t(
                    lang,
                    "limit_title",
                    &[("tool", &tool), ("window", &window), ("pct", &p)],
                )
            };
            out.push(Notice {
                key: format!("limit:{}:{}:{cycle}:{level}", w.tool, w.window),
                kind: "limit".into(),
                title,
                body: t(lang, "limit_body", &[("pct", &p), ("reset", &reset)])
                    .trim()
                    .to_string(),
            });
        }
    }
    if s.notify_resets {
        // Real windows that were at or above the threshold and reset within the last hour.
        let mut st = conn.prepare(
            "SELECT tool, window, MAX(used_percent), resets_at FROM limit_snapshot
             WHERE is_estimate = 0 AND resets_at IS NOT NULL AND resets_at <= ?1 AND resets_at > ?2
             GROUP BY tool, window, resets_at",
        )?;
        let rows: Vec<(String, String, Option<f64>, i64)> = st
            .query_map(params![c.now, c.now - HOUR], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (tool_id, w, max, reset) in rows {
            if max.unwrap_or(0.0) < s.limit_threshold {
                continue;
            }
            let tool = i18n::tool_name(&tool_id);
            let window = i18n::window_name(lang, &w);
            out.push(Notice {
                key: format!("reset:{tool_id}:{w}:{reset}"),
                kind: "reset".into(),
                title: t(lang, "reset_title", &[("tool", &tool), ("window", &window)]),
                body: t(lang, "reset_body", &[]),
            });
        }
    }
    Ok(())
}

fn budget_notices(conn: &Connection, c: &Ctx, out: &mut Vec<Notice>) -> Result<()> {
    if !c.settings.notify_budgets {
        return Ok(());
    }
    let lang = c.lang();
    let statuses = query::budget_status(
        conn,
        c.settings.cost_mode,
        c.today(),
        c.settings.week_starts_monday,
        c.day_fraction(),
    )?;
    for b in statuses {
        if b.fraction < 1.0 {
            continue;
        }
        let fmt = |v: f64| match b.budget.kind {
            BudgetKind::Usd => c.money(v),
            BudgetKind::Tokens => i18n::compact(lang, v),
        };
        let period = t(
            lang,
            match b.budget.period {
                BudgetPeriod::Daily => "period_daily",
                BudgetPeriod::Weekly => "period_weekly",
                BudgetPeriod::Monthly => "period_monthly",
            },
            &[],
        );
        let tool = b
            .budget
            .tool
            .as_deref()
            .map(|x| format!(" ({})", i18n::tool_name(x)))
            .unwrap_or_default();
        out.push(Notice {
            key: format!("budget:{}:{}", b.budget.id.unwrap_or_default(), b.from_day),
            kind: "budget".into(),
            title: t(lang, "budget_title", &[]),
            body: t(
                lang,
                "budget_body",
                &[
                    ("period", &period),
                    ("tool", &tool),
                    ("used", &fmt(b.used)),
                    ("amount", &fmt(b.budget.amount)),
                ],
            ),
        });
    }
    Ok(())
}

fn ratio_text(lang: &str, r: f64) -> String {
    let digits = if r < 10.0 { 1 } else { 0 };
    let s = format!("{r:.digits$}");
    let s = s.trim_end_matches(".0").to_string();
    if lang == "en" {
        s
    } else {
        s.replace('.', ",")
    }
}

/// Explanation of an anomaly's cause, in one sentence.
pub fn cause_text(c: &Ctx, cause: &anomaly::Cause) -> String {
    let lang = c.lang();
    let share = format!("{}", (cause.share * 100.0).round() as i64);
    let unknown = t(lang, "unknown_project", &[]);
    match (cause.kind.as_str(), &cause.session) {
        ("session", Some(sref)) => t(
            lang,
            "cause_session",
            &[
                ("share", &share),
                ("tool", &i18n::tool_name(&sref.source)),
                ("project", sref.project.as_deref().unwrap_or(&unknown)),
                ("start", &c.clock(sref.start_ts)),
                ("end", &c.clock(sref.end_ts)),
            ],
        ),
        ("project", _) => t(
            lang,
            "cause_project",
            &[
                ("share", &share),
                ("project", cause.label.as_deref().unwrap_or(&unknown)),
            ],
        ),
        _ => t(
            lang,
            "cause_model",
            &[
                ("share", &share),
                ("model", cause.label.as_deref().unwrap_or("?")),
            ],
        ),
    }
}

/// Achievements unlocked in the last two days (older ones are history, not news).
fn achievement_notices(conn: &Connection, c: &Ctx, out: &mut Vec<Notice>) -> Result<()> {
    if !c.settings.notify_achievements {
        return Ok(());
    }
    let lang = c.lang();
    for (id, _) in crate::achievements::unlocked_between(conn, c.now - 2 * 86_400_000, c.now + 1)? {
        out.push(Notice {
            key: format!("achievement:{id}"),
            kind: "achievement".into(),
            title: t(lang, "achievement_title", &[]),
            body: i18n::achievement_name(lang, &id),
        });
    }
    Ok(())
}

fn anomaly_notices(conn: &Connection, c: &Ctx, out: &mut Vec<Notice>) -> Result<()> {
    if !c.settings.notify_anomalies {
        return Ok(());
    }
    let lang = c.lang();
    let today = c.today();
    let found = anomaly::detect(
        conn,
        c.settings.cost_mode,
        today,
        today,
        today,
        c.settings.anomaly_min_usd,
    )?;
    for a in found {
        let title = match &a.tool {
            Some(tool) => t(
                lang,
                "anomaly_title_tool",
                &[("tool", &i18n::tool_name(tool))],
            ),
            None => t(lang, "anomaly_title", &[]),
        };
        let mut body = t(
            lang,
            "anomaly_body",
            &[
                ("ratio", &ratio_text(lang, a.ratio)),
                ("spend", &c.money(a.spend)),
            ],
        );
        if let Some(cause) = &a.cause {
            body.push(' ');
            body.push_str(&cause_text(c, cause));
        }
        out.push(Notice {
            key: format!("anomaly:{}:{}", a.day, a.tool.as_deref().unwrap_or("all")),
            kind: "anomaly".into(),
            title,
            body,
        });
    }
    Ok(())
}

/// Context flags of sessions active in the last two hours.
pub fn recent_context_flags(conn: &Connection, c: &Ctx) -> Result<Vec<ContextReport>> {
    context::recent_flags(
        conn,
        c.prices,
        &c.settings.context_overrides,
        c.now - 2 * HOUR,
        c.settings.context_warn_pct,
    )
}

fn context_notices(
    conn: &Connection,
    c: &Ctx,
    flags: &[ContextReport],
    out: &mut Vec<Notice>,
) -> Result<()> {
    if !c.settings.notify_context {
        return Ok(());
    }
    let lang = c.lang();
    for f in flags {
        let advice = t(lang, &format!("advice_{}", f.advice), &[]);
        let tool = i18n::tool_name(&f.source);
        let project = project_of(conn, &f.source, &f.session_id)?
            .unwrap_or_else(|| t(lang, "unknown_project", &[]));
        let body = if f.reason.as_deref() == Some("cost_growth") {
            t(
                lang,
                "context_growth_body",
                &[
                    ("tool", &tool),
                    ("project", &project),
                    ("g", &ratio_text(lang, f.growth.unwrap_or(3.0))),
                    ("advice", &advice),
                ],
            )
        } else {
            t(
                lang,
                "context_body",
                &[
                    ("tool", &tool),
                    ("project", &project),
                    ("pct", &pct(lang, f.peak_pct.unwrap_or(0.0))),
                    ("advice", &advice),
                ],
            )
        };
        out.push(Notice {
            key: format!("context:{}:{}", f.source, f.session_id),
            kind: "context".into(),
            title: t(lang, "context_title", &[]),
            body,
        });
    }
    Ok(())
}

/// The newest weekly report built in the last two days.
fn report_notices(conn: &Connection, c: &Ctx, out: &mut Vec<Notice>) -> Result<()> {
    if !c.settings.weekly_report {
        return Ok(());
    }
    if let Some(r) = crate::report::recent(conn, c.now)?.into_iter().next() {
        let lang = c.lang();
        out.push(Notice {
            key: format!("report:{}", r.week),
            kind: "report".into(),
            title: crate::report::title(&r, lang),
            body: crate::report::summary_line(&r, c.settings, lang),
        });
    }
    Ok(())
}

/// Every notification that is due now and was not sent yet (nothing during quiet hours).
/// Returned notices are marked as sent.
pub fn evaluate(conn: &Connection, c: &Ctx, flags: &[ContextReport]) -> Result<Vec<Notice>> {
    let (_, hour, _) = c.bucketer.bucket(c.now);
    if c.settings.is_quiet(hour as u8) {
        return Ok(Vec::new());
    }
    let mut all = Vec::new();
    limit_notices(conn, c, &mut all)?;
    budget_notices(conn, c, &mut all)?;
    anomaly_notices(conn, c, &mut all)?;
    context_notices(conn, c, flags, &mut all)?;
    achievement_notices(conn, c, &mut all)?;
    report_notices(conn, c, &mut all)?;
    let mut out = Vec::new();
    for n in all {
        if !was_sent(conn, &n.key)? {
            mark_sent(conn, &n.key, c.now)?;
            out.push(n);
        }
    }
    Ok(out)
}

/// Tray tooltip and menu lines.
pub fn tray(conn: &Connection, c: &Ctx) -> Result<TrayInfo> {
    let lang = c.lang();
    let today = c.today();
    let totals = query::totals(
        conn,
        &query::Filters {
            from_day: Some(today),
            to_day: Some(today),
            ..Default::default()
        },
        c.settings.cost_mode,
    )?;
    let today_line = if totals.tokens.total == 0 {
        t(lang, "no_usage", &[])
    } else {
        t(
            lang,
            "today",
            &[
                ("tokens", &i18n::compact(lang, totals.tokens.total as f64)),
                ("cost", &c.money(totals.cost)),
            ],
        )
    };
    let windows = query::limits(conn, c.now)?;
    let pace = forecast::limit_forecasts(conn, &windows, c.now)?;
    let by_key: HashMap<(&str, &str), &LimitForecast> = pace
        .iter()
        .map(|f| ((f.tool.as_str(), f.window.as_str()), f))
        .collect();
    let mut limits = Vec::new();
    for w in windows.iter().filter(|w| w.used_percent.is_some()) {
        limits.push(limit_line(
            c,
            w,
            by_key.get(&(w.tool.as_str(), w.window.as_str())),
        ));
    }
    Ok(TrayInfo {
        today: today_line,
        limits,
    })
}

fn limit_line(c: &Ctx, w: &LimitWindow, f: Option<&&LimitForecast>) -> String {
    let lang = c.lang();
    let used = w.used_percent.unwrap_or(0.0);
    let mut line = format!(
        "{} {}: {}%",
        i18n::tool_name(&w.tool),
        i18n::window_name(lang, &w.window),
        pct(lang, used)
    );
    let extra = match f {
        Some(f) if f.hits_before_reset => f
            .hits_at
            .map(|h| t(lang, "pace_hit", &[("time", &c.clock(h))])),
        Some(f) if f.rate_per_hour.is_some_and(|r| r > 0.0) && used < 100.0 => {
            Some(t(lang, "pace_safe", &[]))
        }
        _ => w.resets_at.filter(|r| *r > c.now).map(|r| {
            t(
                lang,
                "resets_in",
                &[("dur", &i18n::duration(lang, r - c.now))],
            )
        }),
    };
    if let Some(e) = extra {
        line.push_str(" · ");
        line.push_str(&e);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::model::{LimitSnapshot, Tokens, UsageEvent};
    use crate::testutil;

    const NOW: i64 = 1_765_000_000_000; // 2025-12-06T05:46:40Z

    fn settings() -> AppSettings {
        AppSettings {
            language: "en".into(),
            ..Default::default()
        }
    }

    fn snap(tool: &str, pct: f64, at: i64, reset: i64) -> LimitSnapshot {
        LimitSnapshot {
            tool: tool.into(),
            window: "5h".into(),
            used_percent: Some(pct),
            window_minutes: Some(300),
            resets_at: Some(reset),
            observed_at: at,
            is_estimate: false,
            origin: "claude_statusline".into(),
            plan: None,
        }
    }

    fn put(db: &mut Db, s: &[LimitSnapshot]) {
        let tx = db.transaction().unwrap();
        Db::insert_limits(&tx, s).unwrap();
        // Limits are shown for tools in use: give each tool an open-ended subscription.
        for l in s {
            tx.execute(
                "INSERT INTO subscription(tool, plan, monthly_price)
                 SELECT ?1, 'Pro', 20 WHERE NOT EXISTS (SELECT 1 FROM subscription WHERE tool = ?1)",
                [&l.tool],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }

    #[test]
    fn limit_warning_is_sent_once_per_cycle() {
        let mut db = Db::open_in_memory().unwrap();
        let reset = NOW + 2 * HOUR;
        put(&mut db, &[snap("claude_code", 85.0, NOW - 60_000, reset)]);
        let (s, p, b) = (settings(), PriceBook::default(), Bucketer::from_name("UTC"));
        let c = Ctx {
            settings: &s,
            prices: &p,
            bucketer: &b,
            now: NOW,
        };
        let first = evaluate(&db.conn, &c, &[]).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].title, "Claude 5h: 85%");
        assert!(
            first[0].body.contains("Resets at 07:46"),
            "{}",
            first[0].body
        );
        assert!(evaluate(&db.conn, &c, &[]).unwrap().is_empty());
        // Reaching 100% is a second, different notice.
        put(&mut db, &[snap("claude_code", 100.0, NOW, reset)]);
        let full = evaluate(&db.conn, &c, &[]).unwrap();
        assert_eq!(full.len(), 1);
        assert_eq!(full[0].title, "Claude 5h: limit reached");
    }

    #[test]
    fn quiet_hours_defer_notices() {
        let mut db = Db::open_in_memory().unwrap();
        put(
            &mut db,
            &[snap("codex", 90.0, NOW - 60_000, NOW + 4 * HOUR)],
        );
        let mut s = settings();
        s.quiet_hours = true;
        s.quiet_start = 22;
        s.quiet_end = 8; // NOW is 05:46 UTC
        let (p, b) = (PriceBook::default(), Bucketer::from_name("UTC"));
        let c = Ctx {
            settings: &s,
            prices: &p,
            bucketer: &b,
            now: NOW,
        };
        assert!(evaluate(&db.conn, &c, &[]).unwrap().is_empty());
        let later = Ctx {
            now: NOW + 3 * HOUR, // 08:46, window not reset yet
            ..c
        };
        let n = evaluate(&db.conn, &later, &[]).unwrap();
        assert_eq!(n.len(), 1, "{n:?}");
        assert_eq!(n[0].kind, "limit");
    }

    #[test]
    fn context_flag_notifies_once() {
        let db = Db::open_in_memory().unwrap();
        let flag = ContextReport {
            source: "claude_code".into(),
            session_id: "s-1".into(),
            model: Some("claude-sonnet-4-5".into()),
            window: Some(200_000),
            peak_pct: Some(72.0),
            flagged: true,
            reason: Some("context".into()),
            growth: None,
            advice: "compact".into(),
            flagged_at: Some(NOW),
            points: vec![],
        };
        let (s, p, b) = (settings(), PriceBook::default(), Bucketer::from_name("UTC"));
        let c = Ctx {
            settings: &s,
            prices: &p,
            bucketer: &b,
            now: NOW,
        };
        let n = evaluate(&db.conn, &c, std::slice::from_ref(&flag)).unwrap();
        assert_eq!(n.len(), 1);
        assert_eq!(
            n[0].body,
            "Claude session in no project: 72% of the context window. Run /compact."
        );
        assert!(evaluate(&db.conn, &c, &[flag]).unwrap().is_empty());
    }

    #[test]
    fn tray_line_shows_pace() {
        let mut e = UsageEvent::new("claude_code", "e1", "claude-sonnet-4-5", NOW - 60_000);
        e.session_id = Some("s".into());
        e.tokens = Tokens {
            input: 1000,
            output: 500,
            ..Default::default()
        };
        let mut db = testutil::db_with(&[e], "UTC");
        // 50% → 60% over 20 minutes: 30%/h, 100% in 80 minutes, reset in 3 hours.
        put(
            &mut db,
            &[
                snap("claude_code", 50.0, NOW - 20 * 60_000, NOW + 3 * HOUR),
                snap("claude_code", 60.0, NOW, NOW + 3 * HOUR),
            ],
        );
        let (s, p, b) = (settings(), PriceBook::default(), Bucketer::from_name("UTC"));
        let c = Ctx {
            settings: &s,
            prices: &p,
            bucketer: &b,
            now: NOW,
        };
        let info = tray(&db.conn, &c).unwrap();
        assert_eq!(
            info.limits,
            vec!["Claude 5h: 60% · at this pace 100% at 07:06"]
        );
        assert!(
            info.today.starts_with("Today: 1.5K tokens"),
            "{}",
            info.today
        );
    }
}
