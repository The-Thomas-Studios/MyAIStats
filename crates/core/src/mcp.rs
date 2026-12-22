//! Tools of the MCP server (`myaistats-mcp`, F7). The binary only speaks the protocol; the
//! answers are built here so they can be tested without a process.
//!
//! The server opens the database with [`Core::open_read_only`] and never touches the network.
//! Every result carries `warnings`: today's spend above `day_warn_usd`, the caller's session
//! above `statusline_warn_usd`, and limit windows at or above `limit_threshold`.

pub mod install;

use std::path::Path;

use anyhow::{anyhow, bail, Result};
use chrono::Datelike;
use serde_json::{json, Map, Value};

use crate::api::Core;
use crate::query::{
    BreakdownRow, CostMode, Dimension, Filters, LimitWindow, SessionQuery, SessionSort, Totals,
};
use crate::tz::{date_from_day, day_number};

/// A tool as listed to the client.
pub struct ToolDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

fn period_schema(default: &str) -> Value {
    json!({
        "type": "string",
        "enum": ["today", "week", "month", "range", "all"],
        "default": default,
        "description": "today, this week, this month, a date range (from/to), or all data"
    })
}

fn date_schema(what: &str) -> Value {
    json!({ "type": "string", "pattern": "^\\d{4}-\\d{2}-\\d{2}$", "description": what })
}

pub fn tools() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "get_spend",
            title: "Spend",
            description: "AI coding spend (USD, API-equivalent unless the user chose reported cost) and tokens for today, this week, this month or a date range, optionally grouped by tool, model or project.",
            schema: json!({
                "type": "object",
                "properties": {
                    "period": period_schema("today"),
                    "from": date_schema("First day (YYYY-MM-DD) for period=range"),
                    "to": date_schema("Last day (YYYY-MM-DD) for period=range"),
                    "group_by": { "type": "string", "enum": ["tool", "model", "project"] }
                }
            }),
        },
        ToolDef {
            name: "get_limits",
            title: "Limits",
            description: "Current usage-limit windows per tool (for example Claude 5-hour and weekly) as read from the tools themselves, with percent used and when each resets.",
            schema: json!({ "type": "object", "properties": {} }),
        },
        ToolDef {
            name: "get_resets",
            title: "Resets",
            description: "Saved (banked) Claude resets that can be spent now, what early resets gave back (percent of the window and value at API prices) over 7 days, 30 days and all time, and the history of resets: scheduled, unscheduled and saved.",
            schema: json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["scheduled", "unscheduled", "banked"], "description": "Only resets of this kind" },
                    "days": { "type": "integer", "minimum": 1, "maximum": 365, "default": 30, "description": "History length" }
                }
            }),
        },
        ToolDef {
            name: "get_extra_usage",
            title: "Extra usage",
            description: "Claude extra usage (pay-as-you-go beyond the plan) this month: spent, monthly cap, percent, and the month-end amount at the current pace.",
            schema: json!({ "type": "object", "properties": {} }),
        },
        ToolDef {
            name: "get_forecast",
            title: "Forecast",
            description: "Forecast of this month's spend (low, expected, high) and of when each limit window runs out at the current pace.",
            schema: json!({
                "type": "object",
                "properties": { "tool": { "type": "string", "description": "Only this tool id, e.g. claude_code or codex" } }
            }),
        },
        ToolDef {
            name: "get_session_cost",
            title: "Session cost",
            description: "Cost and tokens of one session. Without session_id: the latest session whose project folder matches the working directory (the current session).",
            schema: json!({
                "type": "object",
                "properties": {
                    "session_id": { "type": "string" },
                    "cwd": { "type": "string", "description": "Project folder to match instead of the server's working directory" }
                }
            }),
        },
        ToolDef {
            name: "top_sessions",
            title: "Top sessions",
            description: "The most expensive sessions of a period.",
            schema: json!({
                "type": "object",
                "properties": {
                    "period": period_schema("week"),
                    "from": date_schema("First day for period=range"),
                    "to": date_schema("Last day for period=range"),
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50, "default": 5 }
                }
            }),
        },
        ToolDef {
            name: "get_savings",
            title: "Savings",
            description: "What prompt caching saved and where a cheaper model or tier would have done, with the top recommendations (monthly USD).",
            schema: json!({
                "type": "object",
                "properties": {
                    "period": period_schema("month"),
                    "from": date_schema("First day for period=range"),
                    "to": date_schema("Last day for period=range")
                }
            }),
        },
    ]
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn parse_day(s: &str) -> Result<i64> {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map(day_number)
        .map_err(|_| anyhow!("dates are YYYY-MM-DD, got {s:?}"))
}

fn iso_day(day: i64) -> String {
    date_from_day(day).format("%Y-%m-%d").to_string()
}

fn iso_ts(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Day range of a period: (from, to), `None` for all data.
fn range(core: &Core, args: &Value, default: &str) -> Result<(String, Option<(i64, i64)>)> {
    let cal = core.calendar();
    let today = cal.today;
    let period = str_arg(args, "period").unwrap_or(default).to_string();
    let r = match period.as_str() {
        "today" => Some((today, today)),
        "week" => {
            let dow = (today + 3).rem_euclid(7); // Monday = 0
            let back = if cal.week_starts_monday {
                dow
            } else {
                (dow + 1) % 7
            };
            Some((today - back, today))
        }
        "month" => {
            let d = date_from_day(today);
            Some((today - (d.day() as i64 - 1), today))
        }
        "range" => {
            let from = parse_day(
                str_arg(args, "from").ok_or_else(|| anyhow!("period=range needs from"))?,
            )?;
            let to = match str_arg(args, "to") {
                Some(t) => parse_day(t)?,
                None => today,
            };
            if to < from {
                bail!("`to` is before `from`");
            }
            Some((from, to))
        }
        "all" => None,
        other => bail!("unknown period {other:?}: use today, week, month, range or all"),
    };
    Ok((period, r))
}

fn filters(r: Option<(i64, i64)>) -> Filters {
    Filters {
        from_day: r.map(|x| x.0),
        to_day: r.map(|x| x.1),
        ..Default::default()
    }
}

fn period_json(name: &str, r: Option<(i64, i64)>) -> Value {
    match r {
        Some((a, b)) => json!({ "name": name, "from": iso_day(a), "to": iso_day(b) }),
        None => json!({ "name": name }),
    }
}

fn cost_basis(mode: CostMode) -> &'static str {
    match mode {
        CostMode::Api => "API-equivalent (list prices)",
        CostMode::Reported => "as reported by the tools",
        CostMode::Best => "reported where available, else API-equivalent",
    }
}

fn totals(core: &Core, f: &Filters) -> Result<Totals> {
    let mode = core.settings().cost_mode;
    core.with_read(|db| crate::query::totals(&db.conn, f, mode))
}

fn limits(core: &Core) -> Result<Vec<LimitWindow>> {
    let now = core.now();
    core.with_read(|db| crate::query::limits(&db.conn, now))
}

fn norm_path(p: &str) -> String {
    let p = p.trim().replace('\\', "/");
    let p = p.trim_end_matches('/');
    if cfg!(windows) || cfg!(target_os = "macos") {
        p.to_lowercase()
    } else {
        p.to_string()
    }
}

/// A session as returned by `get_session_cost` and `top_sessions`.
fn session_json(core: &Core, r: &crate::query::SessionRow) -> Value {
    let s = core.settings();
    json!({
        "tool": r.source,
        "toolName": crate::i18n::tool_name(&r.source),
        "sessionId": r.session_id,
        "project": r.project,
        "projectPath": r.project_path,
        "model": r.model,
        "start": iso_ts(r.start_ts),
        "end": iso_ts(r.end_ts),
        "durationMinutes": r.duration_ms / 60_000,
        "requests": r.events,
        "tokens": r.tokens.total,
        "costUsd": round2(r.cost),
        "cost": crate::i18n::money("en", &s.currency, s.currency_rate, r.cost),
        "imported": r.machine == crate::interop::MACHINE,
    })
}

fn session_rows(core: &Core, f: &Filters, limit: i64) -> Result<Vec<crate::query::SessionRow>> {
    let q = SessionQuery {
        sort: SessionSort::Cost,
        ascending: false,
        limit,
        ..Default::default()
    };
    let mode = core.settings().cost_mode;
    Ok(core
        .with_read(|db| crate::query::sessions(&db.conn, f, mode, &q))?
        .rows)
}

/// The latest session whose project folder is `cwd` (or contains it, or lies inside it).
/// `p` with symlinks resolved; a part that does not exist (yet) is kept as written under its
/// nearest existing parent.
fn canonical(p: &Path) -> Option<std::path::PathBuf> {
    let mut rest = Vec::new();
    let mut cur = p;
    loop {
        if let Ok(c) = std::fs::canonicalize(cur) {
            return Some(rest.iter().rev().fold(c, |acc, part| acc.join(part)));
        }
        rest.push(cur.file_name()?.to_os_string());
        cur = cur.parent()?;
    }
}

fn session_for_cwd(core: &Core, cwd: &Path) -> Result<Option<crate::query::SessionRow>> {
    // Compare both the path as given and with symlinks resolved: on macOS a process sees
    // /private/var/… where the tool's log may say /var/… (and the other way round).
    let variants = |p: &Path| -> Vec<String> {
        let mut v = vec![norm_path(&p.to_string_lossy())];
        if let Some(c) = canonical(p) {
            let c = norm_path(&c.to_string_lossy());
            let c = c.strip_prefix("//?/").map(str::to_string).unwrap_or(c);
            if !v.contains(&c) {
                v.push(c);
            }
        }
        v.retain(|x| !x.is_empty());
        v
    };
    let wants = variants(cwd);
    if wants.is_empty() {
        return Ok(None);
    }
    let q = SessionQuery {
        sort: SessionSort::Start,
        ascending: false,
        limit: 500,
        ..Default::default()
    };
    let mode = core.settings().cost_mode;
    let page =
        core.with_read(|db| crate::query::sessions(&db.conn, &Filters::default(), mode, &q))?;
    let mut best: Option<(usize, crate::query::SessionRow)> = None;
    for r in page.rows {
        let Some(project) = r.project_path.as_deref() else {
            continue;
        };
        let paths = variants(Path::new(project));
        // Exact folder first, then the closest parent or child folder.
        let score = paths
            .iter()
            .flat_map(|p| wants.iter().map(move |w| (p, w)))
            .filter_map(|(p, w)| {
                if p == w {
                    Some(0)
                } else if w.starts_with(&format!("{p}/")) || p.starts_with(&format!("{w}/")) {
                    Some(1)
                } else {
                    None
                }
            })
            .min();
        let Some(score) = score else { continue };
        let better = match &best {
            None => true,
            Some((s, b)) => score < *s || (score == *s && r.end_ts > b.end_ts),
        };
        if better {
            best = Some((score, r));
        }
    }
    Ok(best.map(|b| b.1))
}

fn session_by_id(core: &Core, id: &str) -> Result<Option<crate::query::SessionRow>> {
    let q = SessionQuery {
        search: Some(id.to_string()),
        limit: 50,
        ..Default::default()
    };
    let mode = core.settings().cost_mode;
    let page =
        core.with_read(|db| crate::query::sessions(&db.conn, &Filters::default(), mode, &q))?;
    Ok(page
        .rows
        .into_iter()
        .find(|r| r.session_id == id || r.session_id.starts_with(id)))
}

/// Warnings shared by every tool. `session` is the caller's session, if known.
fn warnings(core: &Core, session: Option<&crate::query::SessionRow>) -> Result<Vec<String>> {
    let s = core.settings();
    let money = |usd: f64| crate::i18n::money("en", &s.currency, s.currency_rate, usd);
    let mut out = Vec::new();
    if let Some(r) = session {
        if s.statusline_warn_usd > 0.0 && r.cost >= s.statusline_warn_usd {
            out.push(format!(
                "This {} session already cost {} (warning threshold {}).",
                crate::i18n::tool_name(&r.source),
                money(r.cost),
                money(s.statusline_warn_usd)
            ));
        }
    }
    if s.day_warn_usd > 0.0 {
        let today = core.calendar().today;
        let t = totals(core, &filters(Some((today, today))))?;
        if t.cost >= s.day_warn_usd {
            out.push(format!(
                "Today's spend is {} (warning threshold {}).",
                money(t.cost),
                money(s.day_warn_usd)
            ));
        }
    }
    let windows = limits(core)?;
    for w in &windows {
        let Some(pct) = w.used_percent else { continue };
        if pct >= s.limit_threshold {
            let reset = w
                .resets_at
                .map(|t| format!(", resets {}", iso_ts(t)))
                .unwrap_or_default();
            out.push(format!(
                "{} {} limit at {:.0}%{}.",
                crate::i18n::tool_name(&w.tool),
                window_name(&w.window),
                pct,
                reset
            ));
        }
    }
    Ok(out)
}

fn window_name(w: &str) -> String {
    match w {
        "5h" => "5-hour".into(),
        "weekly" => "weekly".into(),
        other => other.replace("model_weekly:", "weekly ").replace('_', " "),
    }
}

/// Answer one tool call. `cwd` is the server's working directory (the client's project).
pub fn call(core: &Core, name: &str, args: &Value, cwd: Option<&Path>) -> Result<Value> {
    let empty = Value::Object(Map::new());
    let args = if args.is_object() { args } else { &empty };
    let s = core.settings();
    let cwd_arg = str_arg(args, "cwd").map(Path::new);
    let here = cwd_arg.or(cwd);
    // The caller's session, for the session warning of every tool.
    let current = match here {
        Some(p) => session_for_cwd(core, p)?,
        None => None,
    };
    let mut out = match name {
        "get_spend" => {
            let (period, r) = range(core, args, "today")?;
            let f = filters(r);
            let t = totals(core, &f)?;
            let mut v = json!({
                "period": period_json(&period, r),
                "costUsd": round2(t.cost),
                "cost": crate::i18n::money("en", &s.currency, s.currency_rate, t.cost),
                "costBasis": cost_basis(s.cost_mode),
                "tokens": {
                    "total": t.tokens.total,
                    "input": t.tokens.input,
                    "output": t.tokens.output,
                    "reasoning": t.tokens.reasoning,
                    "cacheRead": t.tokens.cache_read,
                    "cacheWrite": t.tokens.cache_write,
                },
                "requests": t.events,
            });
            if let Some(g) = str_arg(args, "group_by") {
                let dim = match g {
                    "tool" => Dimension::Source,
                    "model" => Dimension::Model,
                    "project" => Dimension::Project,
                    other => bail!("group_by is tool, model or project, got {other:?}"),
                };
                let mode = s.cost_mode;
                let rows: Vec<BreakdownRow> =
                    core.with_read(|db| crate::query::breakdown(&db.conn, &f, mode, dim))?;
                v["groups"] = rows
                    .iter()
                    .map(|r| {
                        json!({
                            "key": r.key,
                            "name": if g == "tool" { crate::i18n::tool_name(&r.key) } else { r.key.clone() },
                            "costUsd": round2(r.cost),
                            "tokens": r.tokens.total,
                            "share": (r.share * 1000.0).round() / 1000.0,
                        })
                    })
                    .collect();
            }
            v
        }
        "get_limits" => {
            let windows = limits(core)?;
            json!({
                "windows": windows.iter().map(|w| json!({
                    "tool": w.tool,
                    "toolName": crate::i18n::tool_name(&w.tool),
                    "window": w.window,
                    "usedPercent": w.used_percent.map(|p| (p * 10.0).round() / 10.0),
                    "resetsAt": w.resets_at.map(iso_ts),
                    "observedAt": iso_ts(w.observed_at),
                    "plan": w.plan,
                })).collect::<Vec<_>>(),
                "warnAtPercent": s.limit_threshold,
            })
        }
        "get_resets" => {
            let days = args
                .get("days")
                .and_then(Value::as_i64)
                .unwrap_or(30)
                .clamp(1, 365);
            let kind = str_arg(args, "kind");
            let r = core.call("resets", json!({}))?;
            let history = core.call("reset_timeline", json!({ "days": days, "kind": kind }))?;
            let banked = &r["banked"];
            json!({
                "saved": {
                    "saved": banked["saved"].as_i64().unwrap_or(0),
                    "availableNow": banked["available"].as_i64().unwrap_or(0),
                    "eligible": banked["eligible"],
                    "grants": banked["grants"].as_array().into_iter().flatten().map(|g| {
                        let x = &g["grant"];
                        json!({
                            "label": x["label"],
                            "resetsLeft": x["resetsLeft"],
                            "resetsTotal": x["resetsTotal"],
                            "endsAt": x["endsAt"].as_i64().map(iso_ts),
                            "clears": x["clears"],
                            "usableNow": g["available"],
                            "unavailableReason": x["unavailableReason"],
                        })
                    }).collect::<Vec<_>>(),
                },
                "bonus": r["bonus"],
                "history": history.as_array().into_iter().flatten().map(|h| json!({
                    "tool": h["tool"],
                    "window": h["window"],
                    "kind": h["kind"],
                    "at": h["at"].as_i64().map(iso_ts),
                    "usedBefore": h["usedBefore"],
                    "usedAfter": h["usedAfter"],
                    "expectedAt": h["expectedAt"].as_i64().map(iso_ts),
                    "valueUsd": h["valueUsd"],
                    "savedReset": h["label"],
                })).collect::<Vec<_>>(),
                "spendHints": r["spendHints"],
            })
        }
        "get_extra_usage" => {
            let r = core.call("resets", json!({}))?;
            let f = &r["extraForecast"];
            if f.is_null() {
                json!({ "enabled": false, "note": "No extra usage reported (needs the Anthropic limits opt-in, or extra usage is off)." })
            } else {
                json!({
                    "enabled": true,
                    "usedUsd": f["used"],
                    "monthlyLimitUsd": f["monthlyLimit"],
                    "utilizationPercent": f["utilization"],
                    "projectedMonthEndUsd": f["projected"],
                    "projectedPercent": f["projectedPct"],
                    "monthEndsAt": f["monthEnd"].as_i64().map(iso_ts),
                })
            }
        }
        "get_forecast" => {
            let tool = str_arg(args, "tool");
            let mut v = core.call("forecast", json!({ "tool": tool }))?;
            v["costBasis"] = cost_basis(s.cost_mode).into();
            v
        }
        "get_session_cost" => {
            let row = match str_arg(args, "session_id") {
                Some(id) => session_by_id(core, id)?.ok_or_else(|| anyhow!("no session {id:?}"))?,
                None => current.clone().ok_or_else(|| {
                    anyhow!(
                        "no session found for {}; pass session_id",
                        here.map(|p| p.display().to_string())
                            .unwrap_or_else(|| "the working directory".into())
                    )
                })?,
            };
            let mut v = session_json(core, &row);
            v["active"] = (core.now() - row.end_ts < 30 * 60_000).into();
            // Warnings below are about this session.
            let w = warnings(core, Some(&row))?;
            v["warnings"] = w.into();
            return Ok(v);
        }
        "top_sessions" => {
            let (period, r) = range(core, args, "week")?;
            let limit = args
                .get("limit")
                .and_then(Value::as_i64)
                .unwrap_or(5)
                .clamp(1, 50);
            let rows = session_rows(core, &filters(r), limit)?;
            json!({
                "period": period_json(&period, r),
                "sessions": rows.iter().map(|x| session_json(core, x)).collect::<Vec<_>>(),
            })
        }
        "get_savings" => {
            let (period, r) = range(core, args, "month")?;
            let f = filters(r);
            let prices = core.prices();
            let today = core.calendar().today;
            let sv =
                core.with_read(|db| crate::savings::savings(&db.conn, &f, &prices, &s, today))?;
            json!({
                "period": period_json(&period, r),
                "days": sv.days,
                "cacheSavedUsd": round2(sv.cache_saved),
                "cacheHitRate": sv.cache_hit_rate,
                "cheaperModelSavingUsd": round2(sv.cheaper_saved),
                "recommendations": sv.recommendations,
            })
        }
        other => bail!("unknown tool {other:?}"),
    };
    out["warnings"] = warnings(core, current.as_ref())?.into();
    Ok(out)
}

#[cfg(test)]
mod tests;
