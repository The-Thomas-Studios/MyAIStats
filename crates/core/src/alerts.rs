//! Desktop notifications and tray lines.
//!
//! `evaluate` turns the current state (limits, budgets, anomalies, context flags) into
//! notifications. Each notification has a stable key; a key is sent at most once
//! (`notification_log`). During quiet hours nothing is sent and nothing is marked, so a
//! condition that still holds afterwards is reported then.

use std::collections::HashMap;

use anyhow::Result;
use chrono::{Datelike, TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::anomaly;
use crate::context::{self, ContextReport};
use crate::forecast::{self, LimitForecast};
use crate::i18n::{self, t};
use crate::pricing::PriceBook;
use crate::query::{self, BudgetKind, BudgetPeriod, LimitWindow};
use crate::resets;
use crate::settings::AppSettings;
use crate::tz::Bucketer;

const HOUR: i64 = 3_600_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Notice {
    /// Dedup key, e.g. `limit:claude_code:5h:1765000000000:warn`.
    pub key: String,
    /// `limit`, `reset`, `budget`, `anomaly`, `context`, `achievement`, `report` or `session`.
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

impl Ctx<'_> {
    /// `14:00` today, `Fri 14:00` within a week, else the date and time.
    fn when(&self, ts: i64) -> String {
        let days = self.bucketer.today(ts) - self.today();
        if !(1..7).contains(&days) {
            return self.clock(ts);
        }
        let Some(dt) = Utc.timestamp_millis_opt(ts).single() else {
            return String::new();
        };
        let local = dt.with_timezone(&self.bucketer.tz);
        let wd = local.weekday().num_days_from_monday() as usize;
        format!(
            "{} {}",
            i18n::weekday_short(self.lang(), wd),
            local.format("%H:%M")
        )
    }
}

/// Key of the percent warning of one window cycle (shared with the ETA notice for dedup).
fn warn_key(tool: &str, window: &str, cycle: i64) -> String {
    format!("limit:{tool}:{window}:{cycle}:warn")
}

fn eta_key(tool: &str, window: &str, cycle: i64) -> String {
    format!("eta:{tool}:{window}:{cycle}")
}

/// "Claude weekly runs out Fri 14:00": a window that reaches 100% before its reset at the
/// current pace, within the lead time set in Settings. One per window cycle, and none when the
/// percent warning of the same cycle was already sent (or the other way round).
fn eta_notices(conn: &Connection, c: &Ctx, out: &mut Vec<Notice>) -> Result<()> {
    let s = c.settings;
    if !s.notify_limits {
        return Ok(());
    }
    let lang = c.lang();
    let windows = query::limits(conn, c.now)?;
    for f in forecast::limit_forecasts(conn, &windows, c.now)? {
        let lead = if f.window == "5h" {
            s.eta_lead_5h_minutes as i64 * 60_000
        } else {
            s.eta_lead_weekly_hours as i64 * HOUR
        };
        let Some(hits) = f.hits_at else { continue };
        if lead == 0 || !f.hits_before_reset || f.used_percent >= 100.0 || hits <= c.now {
            continue;
        }
        if hits - c.now > lead {
            continue;
        }
        let cycle = f.resets_at.unwrap_or(c.today());
        if was_sent(conn, &warn_key(&f.tool, &f.window, cycle))? {
            continue;
        }
        // The ETA says more than the percent warning: drop a warning made in the same pass.
        out.retain(|n| n.key != warn_key(&f.tool, &f.window, cycle));
        let reset = f
            .resets_at
            .map(|r| t(lang, "reset_at", &[("time", &c.when(r))]))
            .unwrap_or_default();
        let rate = f.rate_per_hour.unwrap_or(0.0);
        let rate = if rate < 10.0 {
            format!("{:.1}", rate)
        } else {
            format!("{}", rate.round())
        };
        let rate = if lang == "en" {
            rate
        } else {
            rate.replace('.', ",")
        };
        out.push(Notice {
            key: eta_key(&f.tool, &f.window, cycle),
            kind: "limit".into(),
            title: t(
                lang,
                "eta_title",
                &[
                    ("tool", &i18n::tool_name(&f.tool)),
                    ("window", &i18n::window_name(lang, &f.window)),
                    ("time", &c.when(hits)),
                ],
            ),
            body: t(
                lang,
                "eta_body",
                &[
                    ("rate", &rate),
                    ("pct", &pct(lang, f.used_percent)),
                    ("reset", &reset),
                ],
            )
            .trim()
            .to_string(),
        });
    }
    Ok(())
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
            // One warning and one "limit reached" per window cycle; no warning after the
            // ETA notice of the same cycle.
            let cycle = w.resets_at.unwrap_or(c.today());
            let full = used >= 100.0;
            if !full && was_sent(conn, &eta_key(&w.tool, &w.window, cycle))? {
                continue;
            }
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
                key: if full {
                    format!("limit:{}:{}:{cycle}:full", w.tool, w.window)
                } else {
                    warn_key(&w.tool, &w.window, cycle)
                },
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

/// Saved resets about to run out, a good moment to spend one, and unscheduled resets.
fn saved_reset_notices(conn: &Connection, c: &Ctx, out: &mut Vec<Notice>) -> Result<()> {
    let s = c.settings;
    if !s.notify_saved_resets {
        return Ok(());
    }
    let lang = c.lang();
    let claude = crate::sources::claude_code::ID;
    let banked = resets::banked_at(conn, claude, i64::MAX)?.map(|(_, b)| b);
    if let Some(b) = &banked {
        // A grant that still has resets and runs out within a day.
        for g in b
            .grants
            .iter()
            .filter(|g| b.eligible && !g.paused && g.resets_left > 0)
        {
            let Some(end) = g.ends_at.filter(|e| *e > c.now && *e - c.now <= 24 * HOUR) else {
                continue;
            };
            out.push(Notice {
                key: format!("banked_expiring:{}:{end}", g.label),
                kind: "saved_reset".into(),
                title: t(
                    lang,
                    "banked_expiring_title",
                    &[("dur", &i18n::duration(lang, end - c.now))],
                ),
                body: t(
                    lang,
                    "banked_expiring_body",
                    &[
                        ("label", &g.label),
                        ("left", &g.resets_left.to_string()),
                        ("time", &c.clock(end)),
                    ],
                ),
            });
        }
        // A window nearly full with hours to go, while a saved reset could be spent.
        let available = b.available();
        if available > 0 {
            for h in spend_hints(conn, c, b)? {
                let w = &h.window;
                out.push(Notice {
                    key: format!(
                        "spend_hint:{}:{}:{}",
                        w.tool,
                        w.window,
                        w.resets_at.unwrap_or(0)
                    ),
                    kind: "saved_reset".into(),
                    title: t(
                        lang,
                        "spend_hint_title",
                        &[
                            ("tool", &i18n::tool_name(&w.tool)),
                            ("window", &i18n::window_name(lang, &w.window)),
                            ("pct", &pct(lang, w.used_percent.unwrap_or(0.0))),
                        ],
                    ),
                    body: t(
                        lang,
                        "spend_hint_body",
                        &[
                            ("dur", &i18n::duration(lang, h.resets_in)),
                            ("count", &available.to_string()),
                        ],
                    ),
                });
            }
        }
    }
    // Resets before their time that no saved reset explains, from the last six hours.
    for r in resets::list(
        conn,
        c.now - 6 * HOUR,
        c.now,
        Some(resets::ResetKind::Unscheduled),
    )? {
        out.push(Notice {
            key: format!("unscheduled:{}:{}:{}", r.tool, r.window, r.at),
            kind: "reset".into(),
            title: t(
                lang,
                "unscheduled_title",
                &[
                    ("tool", &i18n::tool_name(&r.tool)),
                    ("window", &i18n::window_name(lang, &r.window)),
                ],
            ),
            body: t(
                lang,
                "unscheduled_body",
                &[
                    ("before", &pct(lang, r.used_before.unwrap_or(0.0))),
                    ("after", &pct(lang, r.used_after.unwrap_or(0.0))),
                ],
            ),
        });
    }
    Ok(())
}

/// A window at or above the hint threshold that resets on its own only in more than two hours,
/// and that a saved reset clears.
#[derive(Debug, Clone)]
pub struct SpendHint {
    pub window: LimitWindow,
    pub resets_in: i64,
}

pub fn spend_hints(conn: &Connection, c: &Ctx, b: &resets::Banked) -> Result<Vec<SpendHint>> {
    if b.available() == 0 {
        return Ok(Vec::new());
    }
    let clears: Vec<&str> = b
        .grants
        .iter()
        .filter(|g| g.available(b.eligible))
        .flat_map(|g| g.clears.iter().map(String::as_str))
        .collect();
    let mut out = Vec::new();
    for w in query::limits(conn, c.now)? {
        if w.tool != crate::sources::claude_code::ID {
            continue;
        }
        let (Some(used), Some(reset)) = (w.used_percent, w.resets_at) else {
            continue;
        };
        let clearable = clears.is_empty() || clears.contains(&w.window.as_str());
        if used >= c.settings.reset_hint_pct && reset - c.now > 2 * HOUR && clearable {
            out.push(SpendHint {
                resets_in: reset - c.now,
                window: w,
            });
        }
    }
    Ok(out)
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

/// Sessions that ended (no request for 15 minutes) in the last two hours: cost, tokens and
/// length, once per session.
fn session_end_notices(conn: &Connection, c: &Ctx, out: &mut Vec<Notice>) -> Result<()> {
    let s = c.settings;
    if !s.notify_session_end {
        return Ok(());
    }
    let lang = c.lang();
    let idle = query::ACTIVE_GAP_MS;
    let sql = format!(
        "SELECT source, session_id, project_name, total_tokens, {}, duration_ms, active_ms
         FROM session WHERE end_ts <= ?1 AND end_ts > ?2 AND active_ms >= ?3
         ORDER BY end_ts",
        s.cost_mode.col()
    );
    let mut st = conn.prepare(&sql)?;
    let mut q = st.query(params![
        c.now - idle,
        c.now - idle - 2 * HOUR,
        i64::from(s.session_end_min_minutes) * 60_000
    ])?;
    while let Some(r) = q.next()? {
        let source: String = r.get(0)?;
        let id: String = r.get(1)?;
        let project: Option<String> = r.get(2)?;
        let project = project.unwrap_or_else(|| t(lang, "unknown_project", &[]));
        let tokens: i64 = r.get(3)?;
        let cost: f64 = r.get::<_, Option<f64>>(4)?.unwrap_or(0.0);
        let (duration, active): (i64, i64) = (r.get(5)?, r.get(6)?);
        out.push(Notice {
            key: format!("session_end:{source}:{id}"),
            kind: "session".into(),
            title: t(
                lang,
                "session_end_title",
                &[("tool", &i18n::tool_name(&source)), ("project", &project)],
            ),
            body: t(
                lang,
                "session_end_body",
                &[
                    ("cost", &c.money(cost)),
                    ("tokens", &i18n::compact(lang, tokens as f64)),
                    ("duration", &i18n::duration(lang, duration)),
                    ("active", &i18n::duration(lang, active)),
                ],
            ),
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
    eta_notices(conn, c, &mut all)?;
    saved_reset_notices(conn, c, &mut all)?;
    budget_notices(conn, c, &mut all)?;
    anomaly_notices(conn, c, &mut all)?;
    context_notices(conn, c, flags, &mut all)?;
    achievement_notices(conn, c, &mut all)?;
    report_notices(conn, c, &mut all)?;
    session_end_notices(conn, c, &mut all)?;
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
    if let Some(line) = fallback_line(conn, c)? {
        limits.push(line);
    }
    if let Some(line) = saved_line(conn, c)? {
        limits.push(line);
    }
    Ok(TrayInfo {
        today: today_line,
        limits,
    })
}

/// "Saved resets: 2 · next runs out 17:00" when any can be spent.
fn saved_line(conn: &Connection, c: &Ctx) -> Result<Option<String>> {
    let lang = c.lang();
    let Some((_, b)) = resets::banked_at(conn, crate::sources::claude_code::ID, i64::MAX)? else {
        return Ok(None);
    };
    let count = b.available();
    if count == 0 {
        return Ok(None);
    }
    let next = b
        .grants
        .iter()
        .filter(|g| g.available(b.eligible))
        .filter_map(|g| g.ends_at)
        .filter(|e| *e > c.now)
        .min();
    Ok(Some(match next {
        Some(e) => t(
            lang,
            "tray_saved_expiring",
            &[("count", &count.to_string()), ("time", &c.clock(e))],
        ),
        None => t(lang, "tray_saved", &[("count", &count.to_string())]),
    }))
}

/// Why Claude limits come from the status line although the Anthropic opt-in is on.
pub fn fallback_reason(conn: &Connection, c: &Ctx) -> Result<Option<String>> {
    if !c.settings.claude_oauth_limits {
        return Ok(None);
    }
    let kind: Option<String> = conn
        .query_row(
            "SELECT value FROM setting WHERE key = ?1",
            [crate::api::CLAUDE_LIMITS_ERROR_KIND],
            |r| r.get(0),
        )
        .optional()?
        .filter(|k: &String| !k.is_empty());
    let Some(kind) = kind else { return Ok(None) };
    // Only while the windows shown are not Anthropic's.
    let api_shown = query::limits(conn, c.now)?
        .iter()
        .any(|w| w.tool == crate::sources::claude_code::ID && w.origin == query::API_ORIGIN);
    Ok((!api_shown).then_some(kind))
}

fn fallback_line(conn: &Connection, c: &Ctx) -> Result<Option<String>> {
    let lang = c.lang();
    Ok(fallback_reason(conn, c)?.map(|k| {
        t(
            lang,
            "fallback_line",
            &[("reason", &t(lang, &format!("fallback_{k}"), &[]))],
        )
    }))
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
        Some(f) if f.use_now => w.resets_at.map(|r| {
            t(
                lang,
                "burn_hint",
                &[
                    ("dur", &i18n::duration(lang, r - c.now)),
                    ("pct", &pct(lang, used)),
                ],
            )
        }),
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
    fn eta_notice_replaces_the_percent_warning_and_comes_once() {
        let mut db = Db::open_in_memory().unwrap();
        let reset = NOW + 2 * HOUR;
        // 60% → 84% over the last half hour: 48%/h, 100% in 20 minutes.
        put(
            &mut db,
            &[
                snap("claude_code", 60.0, NOW - 30 * 60_000, reset),
                snap("claude_code", 72.0, NOW - 15 * 60_000, reset),
                snap("claude_code", 84.0, NOW, reset),
            ],
        );
        let (s, p, b) = (settings(), PriceBook::default(), Bucketer::from_name("UTC"));
        let c = Ctx {
            settings: &s,
            prices: &p,
            bucketer: &b,
            now: NOW,
        };
        let n = evaluate(&db.conn, &c, &[]).unwrap();
        assert_eq!(n.len(), 1, "{n:?}");
        assert_eq!(n[0].title, "Claude 5h runs out 06:06");
        assert_eq!(
            n[0].body,
            "At the current pace (48% an hour). 84% used now. Resets at 07:46."
        );
        // Neither the ETA nor the percent warning comes again in this cycle.
        let later = Ctx {
            now: NOW + 5 * 60_000,
            ..c
        };
        assert!(evaluate(&db.conn, &later, &[]).unwrap().is_empty());
    }

    #[test]
    fn eta_notice_waits_for_the_lead_time_and_names_the_weekday() {
        let mut db = Db::open_in_memory().unwrap();
        let reset = NOW + 4 * 24 * HOUR;
        let weekly = |pct: f64, at: i64| LimitSnapshot {
            window: "weekly".into(),
            window_minutes: Some(7 * 24 * 60),
            ..snap("claude_code", pct, at, reset)
        };
        // 2% an hour over the last day: 50% → 100% in 25 hours (Sunday 06:46 UTC).
        put(&mut db, &[weekly(2.0, NOW - 24 * HOUR), weekly(50.0, NOW)]);
        let (p, b) = (PriceBook::default(), Bucketer::from_name("UTC"));
        let with_lead = |hours: u32| AppSettings {
            limit_threshold: 95.0,
            eta_lead_weekly_hours: hours,
            ..settings()
        };
        let ctx = |s| Ctx {
            settings: s,
            prices: &p,
            bucketer: &b,
            now: NOW,
        };
        // 25 hours away, the lead is 12 hours: nothing yet.
        let s = with_lead(12);
        assert!(evaluate(&db.conn, &ctx(&s), &[]).unwrap().is_empty());
        let s = with_lead(48);
        let n = evaluate(&db.conn, &ctx(&s), &[]).unwrap();
        assert_eq!(n.len(), 1, "{n:?}");
        assert_eq!(n[0].title, "Claude weekly runs out Sun 06:46");
        // Off when the lead is 0.
        let mut db2 = Db::open_in_memory().unwrap();
        put(&mut db2, &[weekly(2.0, NOW - 24 * HOUR), weekly(50.0, NOW)]);
        let s = with_lead(0);
        let c = ctx(&s);
        assert!(evaluate(&db2.conn, &c, &[]).unwrap().is_empty());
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

    fn saved(ends_in: i64, clears: &[&str]) -> resets::Banked {
        resets::Banked {
            eligible: true,
            ineligible_reason: None,
            grants: vec![resets::Grant {
                label: "Holiday reset".into(),
                resets_total: 2,
                resets_left: 1,
                starts_at: Some(NOW - 10 * 24 * HOUR),
                ends_at: Some(NOW + ends_in),
                clears: clears.iter().map(|c| c.to_string()).collect(),
                paused: false,
                usable_now: true,
            }],
        }
    }

    #[test]
    fn saved_reset_runs_out_and_a_full_window_hints_to_spend_it() {
        let mut db = Db::open_in_memory().unwrap();
        put(
            &mut db,
            &[snap("claude_code", 90.0, NOW - 60_000, NOW + 3 * HOUR)],
        );
        resets::store_banked(
            &db.conn,
            "claude_code",
            NOW - 60_000,
            &saved(20 * HOUR, &["5h"]),
        )
        .unwrap();
        let (s, p, b) = (settings(), PriceBook::default(), Bucketer::from_name("UTC"));
        let c = Ctx {
            settings: &s,
            prices: &p,
            bucketer: &b,
            now: NOW,
        };
        let n = evaluate(&db.conn, &c, &[]).unwrap();
        let saved_n: Vec<_> = n.iter().filter(|n| n.kind == "saved_reset").collect();
        assert_eq!(saved_n.len(), 2, "{n:?}");
        assert_eq!(saved_n[0].title, "A saved reset runs out in 20h");
        assert!(
            saved_n[0].body.contains("Holiday reset"),
            "{}",
            saved_n[0].body
        );
        assert_eq!(saved_n[1].title, "Claude 5h: 90% — time for a saved reset?");
        // Each is sent once.
        assert!(evaluate(&db.conn, &c, &[])
            .unwrap()
            .iter()
            .all(|n| n.kind != "saved_reset"));
        let info = tray(&db.conn, &c).unwrap();
        assert_eq!(
            info.limits.last().unwrap(),
            "Saved resets: 1 · next runs out Dec 7 01:46"
        );

        // Below the threshold, or with two hours or less to go, there is no hint.
        let mut high = settings();
        high.reset_hint_pct = 95.0;
        let c2 = Ctx {
            settings: &high,
            ..c
        };
        let b2 = resets::banked_at(&db.conn, "claude_code", i64::MAX)
            .unwrap()
            .unwrap()
            .1;
        assert!(spend_hints(&db.conn, &c2, &b2).unwrap().is_empty());
        let late = Ctx {
            now: NOW + 90 * 60_000,
            ..c
        };
        assert!(spend_hints(&db.conn, &late, &b2).unwrap().is_empty());
        // A saved reset that clears only the weekly window gives no hint for the 5-hour one.
        resets::store_banked(&db.conn, "claude_code", NOW, &saved(20 * HOUR, &["weekly"])).unwrap();
        let b3 = resets::banked_at(&db.conn, "claude_code", i64::MAX)
            .unwrap()
            .unwrap()
            .1;
        assert!(spend_hints(&db.conn, &c, &b3).unwrap().is_empty());
        // Turned off, nothing is sent.
        let mut off = settings();
        off.notify_saved_resets = false;
        let db2 = Db::open_in_memory().unwrap();
        resets::store_banked(&db2.conn, "claude_code", NOW, &saved(HOUR, &[])).unwrap();
        let c3 = Ctx {
            settings: &off,
            ..c
        };
        assert!(evaluate(&db2.conn, &c3, &[]).unwrap().is_empty());
    }

    #[test]
    fn an_unscheduled_reset_is_told_at_once() {
        let mut db = Db::open_in_memory().unwrap();
        let mut a = snap("claude_code", 80.0, NOW - 2 * HOUR, NOW + 48 * HOUR);
        a.window = "weekly".into();
        a.window_minutes = Some(10080);
        let mut b2 = snap("claude_code", 4.0, NOW - HOUR, NOW + 7 * 24 * HOUR);
        b2.window = "weekly".into();
        b2.window_minutes = Some(10080);
        put(&mut db, &[a, b2]);
        resets::detect(&db.conn).unwrap();
        let (s, p, b) = (settings(), PriceBook::default(), Bucketer::from_name("UTC"));
        let c = Ctx {
            settings: &s,
            prices: &p,
            bucketer: &b,
            now: NOW,
        };
        let n = evaluate(&db.conn, &c, &[]).unwrap();
        let r: Vec<_> = n.iter().filter(|n| n.kind == "reset").collect();
        assert_eq!(r.len(), 1, "{n:?}");
        assert_eq!(r[0].title, "Claude weekly: unscheduled reset");
        assert!(
            r[0].body.contains("80%") && r[0].body.contains("4%"),
            "{}",
            r[0].body
        );
        assert!(evaluate(&db.conn, &c, &[])
            .unwrap()
            .iter()
            .all(|n| n.kind != "reset"));
    }

    #[test]
    fn tray_tells_why_limits_come_from_the_status_line() {
        let mut db = Db::open_in_memory().unwrap();
        put(
            &mut db,
            &[snap("claude_code", 20.0, NOW - 60_000, NOW + 40 * 60_000)],
        );
        let mut s = settings();
        s.claude_oauth_limits = true;
        db.conn
            .execute(
                "INSERT INTO setting(key, value) VALUES (?1, 'expired')",
                [crate::api::CLAUDE_LIMITS_ERROR_KIND],
            )
            .unwrap();
        let (p, b) = (PriceBook::default(), Bucketer::from_name("UTC"));
        let c = Ctx {
            settings: &s,
            prices: &p,
            bucketer: &b,
            now: NOW,
        };
        assert_eq!(
            fallback_reason(&db.conn, &c).unwrap().as_deref(),
            Some("expired")
        );
        let info = tray(&db.conn, &c).unwrap();
        // Little used with 40 minutes to the reset: the rest of the window would be lost.
        assert_eq!(
            info.limits,
            vec![
                "Claude 5h: 20% · resets in 40m with 20% used: start a heavy task now",
                "Claude: limits from the status line — the login expired",
            ]
        );
        // Once Anthropic's own numbers are shown again, there is no fallback.
        let mut api = snap("claude_code", 21.0, NOW, NOW + 40 * 60_000);
        api.origin = "claude_oauth".into();
        put(&mut db, &[api]);
        assert_eq!(fallback_reason(&db.conn, &c).unwrap(), None);
        // With the opt-in off, the status line is the normal source, not a fallback.
        let off = settings();
        let c = Ctx {
            settings: &off,
            ..c
        };
        assert_eq!(fallback_reason(&db.conn, &c).unwrap(), None);
    }

    #[test]
    fn a_finished_session_is_summed_up_once() {
        let ev = |key: &str, session: &str, ts: i64| {
            let mut e = UsageEvent::new("claude_code", key, "claude-sonnet-4-5", ts);
            e.session_id = Some(session.into());
            e.project_path = Some("/home/demo/atlas".into());
            e.cost_reported = Some(0.5);
            e.tokens = Tokens {
                input: 30_000,
                output: 2_000,
                ..Default::default()
            };
            e
        };
        let m = 60_000;
        let events = vec![
            // Ended 20 minutes ago after 40 minutes of work: reported.
            ev("a1", "done", NOW - 60 * m),
            ev("a2", "done", NOW - 50 * m),
            ev("a3", "done", NOW - 40 * m),
            ev("a4", "done", NOW - 30 * m),
            ev("a5", "done", NOW - 20 * m),
            // Still running (last request 5 minutes ago): not yet.
            ev("b1", "running", NOW - 30 * m),
            ev("b2", "running", NOW - 20 * m),
            ev("b3", "running", NOW - 5 * m),
            // Too short (2 minutes of work).
            ev("c1", "short", NOW - 40 * m),
            ev("c2", "short", NOW - 38 * m),
            // Ended yesterday: old news.
            ev("d1", "old", NOW - 30 * HOUR),
            ev("d2", "old", NOW - 29 * HOUR),
        ];
        let db = testutil::db_with(&events, "UTC");
        let (mut s, p, b) = (settings(), PriceBook::default(), Bucketer::from_name("UTC"));
        s.cost_mode = query::CostMode::Reported;
        let c = Ctx {
            settings: &s,
            prices: &p,
            bucketer: &b,
            now: NOW,
        };
        let out = evaluate(&db.conn, &c, &[]).unwrap();
        let ends: Vec<&Notice> = out.iter().filter(|n| n.kind == "session").collect();
        assert_eq!(ends.len(), 1, "{out:?}");
        assert_eq!(ends[0].key, "session_end:claude_code:done");
        assert_eq!(ends[0].title, "Session finished: Claude · atlas");
        assert_eq!(ends[0].body, "$2.50 · 160K tokens · 40m (40m active)");
        // Once only.
        assert!(evaluate(&db.conn, &c, &[])
            .unwrap()
            .iter()
            .all(|n| n.kind != "session"));

        // Turned off: nothing.
        let db = testutil::db_with(&events, "UTC");
        let mut off = s.clone();
        off.notify_session_end = false;
        let c = Ctx {
            settings: &off,
            prices: &p,
            bucketer: &b,
            now: NOW,
        };
        assert!(evaluate(&db.conn, &c, &[])
            .unwrap()
            .iter()
            .all(|n| n.kind != "session"));
    }
}
