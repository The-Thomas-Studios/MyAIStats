//! How well sessions use their money: the fixed context sent with every request, compactions,
//! spend lost to failed, refused and interrupted calls, a health grade per session, permission
//! prompts, MCP servers and skills that are loaded but not used, and the subagent tree.
//!
//! Everything here reads numbers and names the parsers stored as [`crate::model::Mark`]s and
//! tool calls; no text is ever read. Tools that do not write a kind of data are listed in
//! [`Coverage`] so the interface can say so instead of showing zeros.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{params_from_iter, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::model::Tokens;
use crate::pricing::PriceBook;
use crate::query::{CostMode, Filters, Where};

/// The kinds of [`crate::model::Mark`] and what their fields hold.
///
/// | kind | name | detail | value | value2 |
/// |---|---|---|---|---|
/// | `compact` | `auto`, `manual`, `unknown` | – | tokens before | tokens after |
/// | `permission` | `allow`, `deny` | call id | – | 1 when the user was asked |
/// | `interrupt` | – | call id, if a call was cut | – | – |
/// | `skill` | skill name | call id | – | – |
/// | `command` | slash command | – | – | – |
/// | `task` | subagent type | call id | – | – |
/// | `spawn` | subagent id | call id | – | – |
/// | `ctx` | `instructions`, `skills`, `mcp`, `agents` | file path or server | tokens | items |
/// | `skills_listed` | – | skill names, one per line | – | – |
pub enum MarkKind {}

/// Which tools write which data (by what their logs hold).
pub fn coverage() -> Vec<Coverage> {
    let all = |s: &str| Coverage {
        source: s.into(),
        context: true,
        compactions: true,
        permissions: true,
        interrupts: true,
        skills: true,
        subagents: true,
        tool_calls: true,
    };
    vec![
        all("claude_code"),
        Coverage {
            source: "codex".into(),
            context: true,
            compactions: true,
            permissions: false,
            interrupts: true,
            skills: false,
            subagents: false,
            tool_calls: true,
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Coverage {
    pub source: String,
    /// Sizes of instruction files, skill lists and MCP instructions (Codex: AGENTS.md only).
    pub context: bool,
    pub compactions: bool,
    pub permissions: bool,
    pub interrupts: bool,
    pub skills: bool,
    pub subagents: bool,
    pub tool_calls: bool,
}

/// Tools whose parsers read tool calls (for losses and health). The others' logs either do not
/// hold them or hold them in a form MyAIStats does not read.
const WITH_CALLS: [&str; 2] = ["claude_code", "codex"];

// ------------------------------------------------------------------------------- the report

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Efficiency {
    pub sessions: i64,
    pub cost: f64,
    /// Days the period covers (for the monthly estimates).
    pub days: f64,
    pub context: ContextWeight,
    pub compactions: Compactions,
    pub losses: Losses,
    pub health: Health,
    pub permissions: Permissions,
    pub unused: UnusedItems,
    pub coverage: Vec<Coverage>,
    /// Tools in the period whose logs hold none of this.
    pub silent: Vec<String>,
}

// ---- 1. context weight

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextPart {
    /// `instructions`, `skills`, `mcp`, `agents`.
    pub category: String,
    /// File path, MCP server; empty for the skill and agent lists.
    pub name: String,
    /// Average tokens per session it was loaded in.
    pub tokens: i64,
    pub sessions: i64,
    /// Requests that carried it.
    pub requests: i64,
    /// What sending it cost over the period (cache-read price of each session's model).
    pub cost: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextProject {
    pub project: String,
    pub sessions: i64,
    /// Average prompt of the first request: system prompt, tools, instructions, first message.
    pub start_tokens: i64,
    /// Average tokens of the known fixed parts.
    pub fixed_tokens: i64,
    pub cost: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextTip {
    /// `trim_file`, `unused_mcp`, `many_skills`, `big_start`.
    pub kind: String,
    pub name: String,
    pub tokens: i64,
    /// Estimated saving per month if it went away.
    pub month: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextWeight {
    /// Average first-request prompt over all sessions (every tool writes this).
    pub start_tokens: i64,
    /// Totals per category.
    pub categories: Vec<ContextPart>,
    pub parts: Vec<ContextPart>,
    pub projects: Vec<ContextProject>,
    /// Cost of the known fixed parts over the period and per month.
    pub cost: f64,
    pub month: f64,
    pub tips: Vec<ContextTip>,
}

// ---- 2. compactions

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CompactionProject {
    pub project: String,
    pub compactions: i64,
    pub sessions: i64,
    /// Sessions of the project that compacted at least once.
    pub compacted_sessions: i64,
    pub cost: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Compactions {
    pub auto: i64,
    pub manual: i64,
    pub unknown: i64,
    /// Sessions of tools that log compactions, and how many of them compacted.
    pub sessions: i64,
    pub compacted_sessions: i64,
    /// Tokens read and written by the compactions themselves.
    pub tokens: i64,
    /// Estimate: the context read at the cache price, the summary at the output price.
    pub cost: f64,
    pub projects: Vec<CompactionProject>,
}

// ---- 3. losses

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LossSession {
    pub source: String,
    pub session_id: String,
    pub project: Option<String>,
    pub cost: f64,
    pub lost: f64,
    pub failed: i64,
    pub refused: i64,
    pub interrupted: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Losses {
    pub failed_calls: i64,
    pub refused_calls: i64,
    pub interrupted: i64,
    pub api_errors: i64,
    pub rate_limits: i64,
    /// Spend on the requests that made failed, refused or interrupted calls (each request's
    /// cost split over its calls) plus reading the error results back.
    pub failed_cost: f64,
    pub refused_cost: f64,
    pub interrupted_cost: f64,
    pub tokens: i64,
    pub cost: f64,
    /// `cost` ÷ spend of the tools that log tool calls.
    pub share: f64,
    pub sessions: Vec<LossSession>,
}

// ---- 4. health

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Penalty {
    /// `loops`, `rereads`, `compactions`, `failed_calls`, `api_errors`, `interruptions`.
    pub kind: String,
    pub count: i64,
    pub points: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionHealth {
    pub source: String,
    pub session_id: String,
    pub project: Option<String>,
    pub start_ts: i64,
    pub cost: f64,
    pub requests: i64,
    pub score: i64,
    pub grade: String,
    pub penalties: Vec<Penalty>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Health {
    /// Sessions graded A, B, C, D, F.
    pub grades: Vec<i64>,
    pub average: Option<f64>,
    pub worst: Vec<SessionHealth>,
}

// ---- 5. permissions

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PermissionTool {
    pub tool: String,
    pub asked: i64,
    pub allowed: i64,
    pub denied: i64,
    /// Refused by a rule or the mode, without asking.
    pub blocked: i64,
    pub wait_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Permissions {
    pub asked: i64,
    pub allowed: i64,
    pub denied: i64,
    pub blocked: i64,
    /// Time spent waiting for an answer (each wait capped at 30 minutes).
    pub wait_ms: i64,
    pub tools: Vec<PermissionTool>,
    /// Rules to add to `.claude/settings.json`; shown and copied, never written.
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    /// Shell tools asked often: rules for them need the exact commands, which are not logged.
    pub shell_asked: i64,
}

// ---- 6. unused

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UsageItem {
    /// `mcp`, `skill`, `command`.
    pub kind: String,
    pub name: String,
    /// Sessions it was loaded in (for MCP servers and skills).
    pub loaded: i64,
    pub uses: i64,
    /// Average context tokens it takes in a session it is loaded in.
    pub tokens: i64,
    pub cost: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UnusedItems {
    pub items: Vec<UsageItem>,
    /// Items loaded in at least five sessions and used in at most one in twenty of them.
    pub idle: i64,
    pub idle_cost: f64,
}

// --------------------------------------------------------------------------- pure functions

/// Health score and the penalties behind it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Signals {
    pub requests: i64,
    pub calls: i64,
    /// Identical calls beyond the second in a session.
    pub repeats: i64,
    /// Reads of the same file beyond the second.
    pub rereads: i64,
    pub compactions: i64,
    pub failed: i64,
    pub api_errors: i64,
    pub interruptions: i64,
}

pub fn score(s: &Signals) -> (i64, Vec<Penalty>) {
    let mut out = Vec::new();
    let mut add = |kind: &str, count: i64, points: i64| {
        if count > 0 && points > 0 {
            out.push(Penalty {
                kind: kind.into(),
                count,
                points,
            });
        }
    };
    add("loops", s.repeats, (s.repeats * 4).min(25));
    add("rereads", s.rereads, (s.rereads * 2).min(20));
    add("compactions", s.compactions, (s.compactions * 8).min(24));
    let fail_share = if s.calls > 0 {
        s.failed as f64 / s.calls as f64
    } else {
        0.0
    };
    // A few failed calls are normal (a test that fails, a missing file).
    let fail_points = ((fail_share - 0.05).max(0.0) * 100.0).round() as i64;
    add("failed_calls", s.failed, fail_points.min(20));
    add("api_errors", s.api_errors, (s.api_errors * 2).min(10));
    add(
        "interruptions",
        s.interruptions,
        (s.interruptions * 5).min(15),
    );
    out.sort_by_key(|p| std::cmp::Reverse(p.points));
    let total: i64 = out.iter().map(|p| p.points).sum();
    ((100 - total).max(0), out)
}

pub fn grade(score: i64) -> &'static str {
    match score {
        90.. => "A",
        80..=89 => "B",
        70..=79 => "C",
        60..=69 => "D",
        _ => "F",
    }
}

/// Repeats beyond the second of each identical call, and reads beyond the second of each file.
pub fn repeats_and_rereads<'a>(
    calls: impl Iterator<Item = (&'a str, Option<&'a str>, Option<&'a str>)>,
) -> (i64, i64) {
    let mut by_hash: HashMap<&str, i64> = HashMap::new();
    let mut by_file: HashMap<&str, i64> = HashMap::new();
    for (kind, hash, file) in calls {
        if let Some(h) = hash {
            *by_hash.entry(h).or_default() += 1;
        }
        if kind == "read" {
            if let Some(f) = file {
                *by_file.entry(f).or_default() += 1;
            }
        }
    }
    let beyond = |m: HashMap<&str, i64>| m.values().map(|n| (n - 2).max(0)).sum();
    (beyond(by_hash), beyond(by_file))
}

/// The settings rules suggested from permission answers: tools allowed in at least 95% of at
/// least three answers go to `allow`, tools only ever refused (twice or more) go to `deny`.
/// Shell tools are left out: a rule for them needs the exact command.
pub fn suggest(tools: &[PermissionTool]) -> (Vec<String>, Vec<String>, i64) {
    let mut allow = Vec::new();
    let mut deny = Vec::new();
    let mut shell = 0;
    for t in tools {
        let is_shell = crate::agents::action_kind(&t.tool) == "command";
        if is_shell {
            shell += t.asked;
            continue;
        }
        // Almost always allowed: one refusal in twenty answers does not stop the suggestion.
        if t.asked >= 3 && t.denied * 20 <= t.asked {
            allow.push(t.tool.clone());
        } else if t.denied >= 2 && t.allowed == 0 {
            deny.push(t.tool.clone());
        }
    }
    allow.sort();
    deny.sort();
    (allow, deny, shell)
}

/// `mcp__my-server__tool` → `my_server`; server names are compared in this form.
pub fn server_key(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// The MCP server of a tool name like `mcp__server__tool`.
pub fn mcp_server(tool: &str) -> Option<String> {
    let rest = tool.strip_prefix("mcp__")?;
    let (server, _) = rest.split_once("__")?;
    Some(server_key(server))
}

fn item<'a>(
    items: &'a mut HashMap<(String, String), UsageItem>,
    kind: &str,
    name: &str,
) -> &'a mut UsageItem {
    let key = (
        kind.to_string(),
        if kind == "mcp" {
            server_key(name)
        } else {
            name.to_string()
        },
    );
    items.entry(key).or_insert_with(|| UsageItem {
        kind: kind.into(),
        name: name.into(),
        ..Default::default()
    })
}

/// USD per token read from the cache for a model (input price when there is no cache price).
fn cache_price(prices: &PriceBook, model: &str) -> f64 {
    let t = Tokens {
        cache_read: 1_000_000,
        ..Default::default()
    };
    prices
        .cost_for("", model, &t, false)
        .0
        .map_or(0.0, |c| c / 1_000_000.0)
}

fn output_price(prices: &PriceBook, model: &str) -> f64 {
    let t = Tokens {
        output: 1_000_000,
        ..Default::default()
    };
    prices
        .cost_for("", model, &t, false)
        .0
        .map_or(0.0, |c| c / 1_000_000.0)
}

// ------------------------------------------------------------------------------ the query

type Key = (String, String);

struct Sess {
    project: Option<String>,
    model: Option<String>,
    events: i64,
    cost: f64,
    start_ts: i64,
    start_prompt: i64,
}

struct MarkRow {
    kind: String,
    name: String,
    detail: String,
    value: i64,
    value2: i64,
    ts: i64,
}

struct CallRow {
    call_id: String,
    event_key: Option<String>,
    ts: Option<i64>,
    name: String,
    kind: String,
    file: Option<String>,
    hash: Option<String>,
    result_tokens: i64,
    is_error: bool,
}

fn sessions(conn: &Connection, f: &Filters, mode: CostMode) -> Result<HashMap<Key, Sess>> {
    let w = Where::new(f, true, true);
    let sql = format!(
        "SELECT source, session_id, project_name, main_model, events, {}, start_ts FROM session {}",
        mode.col(),
        w.sql
    );
    let mut st = conn.prepare(&sql)?;
    let mut q = st.query(params_from_iter(w.params.iter()))?;
    let mut out = HashMap::new();
    while let Some(r) = q.next()? {
        out.insert(
            (r.get(0)?, r.get(1)?),
            Sess {
                project: r.get(2)?,
                model: r.get(3)?,
                events: r.get(4)?,
                cost: r.get(5)?,
                start_ts: r.get(6)?,
                start_prompt: 0,
            },
        );
    }
    Ok(out)
}

/// The prompt of each session's first main-agent request. Cloud sessions are left out: they
/// are stored as daily totals, not requests.
fn start_prompts(conn: &Connection, s: &mut HashMap<Key, Sess>, from: i64) -> Result<()> {
    let mut st = conn.prepare(
        "SELECT source, session_id, input + cache_read + cache_write_5m + cache_write_1h, min(ts)
         FROM usage_event WHERE ts >= ?1 AND is_subagent = 0 AND session_id IS NOT NULL
           AND dedup_key NOT LIKE 'cloud:%'
         GROUP BY source, session_id",
    )?;
    let mut q = st.query([from])?;
    while let Some(r) = q.next()? {
        if let Some(x) = s.get_mut(&(r.get(0)?, r.get(1)?)) {
            x.start_prompt = r.get(2)?;
        }
    }
    Ok(())
}

fn marks(
    conn: &Connection,
    s: &HashMap<Key, Sess>,
    from: i64,
) -> Result<HashMap<Key, Vec<MarkRow>>> {
    let mut st = conn.prepare(
        "SELECT source, session_id, kind, name, detail, value, value2, ts FROM session_mark
         WHERE ts >= ?1",
    )?;
    let mut q = st.query([from])?;
    let mut out: HashMap<Key, Vec<MarkRow>> = HashMap::new();
    while let Some(r) = q.next()? {
        let key: Key = (r.get(0)?, r.get(1)?);
        if !s.contains_key(&key) {
            continue;
        }
        out.entry(key).or_default().push(MarkRow {
            kind: r.get(2)?,
            name: r.get(3)?,
            detail: r.get(4)?,
            value: r.get(5)?,
            value2: r.get(6)?,
            ts: r.get(7)?,
        });
    }
    Ok(out)
}

fn calls(
    conn: &Connection,
    s: &HashMap<Key, Sess>,
    from: i64,
) -> Result<HashMap<Key, Vec<CallRow>>> {
    let mut st = conn.prepare(
        "SELECT source, session_id, call_id, event_key, ts, name, kind, file_path, input_hash,
                COALESCE(result_tokens, 0), is_error
         FROM tool_call WHERE ts >= ?1 AND session_id IS NOT NULL",
    )?;
    let mut q = st.query([from])?;
    let mut out: HashMap<Key, Vec<CallRow>> = HashMap::new();
    while let Some(r) = q.next()? {
        let key: Key = (r.get(0)?, r.get(1)?);
        if !s.contains_key(&key) {
            continue;
        }
        out.entry(key).or_default().push(CallRow {
            call_id: r.get(2)?,
            event_key: r.get(3)?,
            ts: r.get(4)?,
            name: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
            kind: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
            file: r.get(7)?,
            hash: r.get(8)?,
            result_tokens: r.get(9)?,
            is_error: r.get::<_, i64>(10)? != 0,
        });
    }
    Ok(out)
}

/// Cost and model of the given requests.
fn event_costs(
    conn: &Connection,
    keys: &HashSet<String>,
    mode: CostMode,
) -> Result<HashMap<String, (f64, String)>> {
    let mut out = HashMap::new();
    let col = match mode {
        CostMode::Api => "COALESCE(cost_api, 0)",
        CostMode::Reported => "COALESCE(cost_reported, 0)",
        CostMode::Best => "COALESCE(cost_reported, cost_api, 0)",
    };
    let keys: Vec<&String> = keys.iter().collect();
    for chunk in keys.chunks(400) {
        let sql = format!(
            "SELECT dedup_key, {col}, model FROM usage_event WHERE dedup_key IN ({})",
            vec!["?"; chunk.len()].join(",")
        );
        let mut st = conn.prepare(&sql)?;
        let mut q = st.query(params_from_iter(chunk.iter()))?;
        while let Some(r) = q.next()? {
            out.insert(r.get(0)?, (r.get(1)?, r.get(2)?));
        }
    }
    Ok(out)
}

fn api_errors(
    conn: &Connection,
    s: &HashMap<Key, Sess>,
    from: i64,
) -> Result<HashMap<Key, (i64, i64)>> {
    let mut st = conn.prepare(
        "SELECT source, session_id, kind FROM api_error WHERE ts >= ?1 AND session_id IS NOT NULL",
    )?;
    let mut q = st.query([from])?;
    let mut out: HashMap<Key, (i64, i64)> = HashMap::new();
    while let Some(r) = q.next()? {
        let key: Key = (r.get(0)?, r.get(1)?);
        if !s.contains_key(&key) {
            continue;
        }
        let kind: String = r.get(2)?;
        let e = out.entry(key).or_default();
        if kind == "rate_limit" || kind == "limit" {
            e.1 += 1;
        } else {
            e.0 += 1;
        }
    }
    Ok(out)
}

/// The whole efficiency report for the filters.
pub fn report(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    prices: &PriceBook,
    bucketer: &crate::tz::Bucketer,
    now: i64,
) -> Result<Efficiency> {
    let mut sess = sessions(conn, f, mode)?;
    let from = sess.values().map(|s| s.start_ts).min().unwrap_or(now);
    let to = f
        .to_day
        .map_or(now, |d| bucketer.day_start_ms(d + 1).min(now));
    let first = f
        .from_day
        .map_or(from, |d| bucketer.day_start_ms(d))
        .min(to);
    let days = ((to - first) as f64 / 86_400_000.0).max(1.0);
    let per_month = 30.0 / days;
    start_prompts(conn, &mut sess, from)?;
    let marks = marks(conn, &sess, from)?;
    let calls = calls(conn, &sess, from)?;
    let errors = api_errors(conn, &sess, from)?;

    let mut out = Efficiency {
        sessions: sess.len() as i64,
        cost: sess.values().map(|s| s.cost).sum(),
        days,
        coverage: coverage(),
        ..Default::default()
    };
    let covered: HashSet<&str> = WITH_CALLS.iter().copied().collect();
    let mut silent: HashSet<String> = sess
        .keys()
        .map(|k| k.0.clone())
        .filter(|s| !covered.contains(s.as_str()))
        .collect();
    let mut silent_list: Vec<String> = silent.drain().collect();
    silent_list.sort();
    out.silent = silent_list;

    // ---- 1. context weight
    {
        let mut parts: HashMap<(String, String), ContextPart> = HashMap::new();
        let mut cats: HashMap<String, ContextPart> = HashMap::new();
        let mut projects: HashMap<String, (i64, i64, i64, f64)> = HashMap::new();
        let mut start_sum = 0i64;
        let mut start_n = 0i64;
        for (key, s) in &sess {
            let price = s.model.as_deref().map_or(0.0, |m| cache_price(prices, m));
            // Latest size of each part in the session.
            let mut latest: HashMap<(String, String), (i64, i64)> = HashMap::new();
            for m in marks.get(key).into_iter().flatten() {
                if m.kind != "ctx" {
                    continue;
                }
                let e = latest
                    .entry((m.name.clone(), m.detail.clone()))
                    .or_insert((m.ts, m.value));
                if m.ts >= e.0 {
                    *e = (m.ts, m.value);
                }
            }
            let mut fixed = 0;
            let mut by_cat: HashMap<String, i64> = HashMap::new();
            for ((cat, name), (_, tokens)) in latest {
                fixed += tokens;
                *by_cat.entry(cat.clone()).or_default() += tokens;
                let p = parts
                    .entry((cat.clone(), name.clone()))
                    .or_insert(ContextPart {
                        category: cat,
                        name,
                        ..Default::default()
                    });
                p.tokens += tokens;
                p.sessions += 1;
                p.requests += s.events;
                p.cost += tokens as f64 * s.events as f64 * price;
            }
            for (cat, tokens) in by_cat {
                let c = cats.entry(cat.clone()).or_insert(ContextPart {
                    category: cat,
                    ..Default::default()
                });
                c.tokens += tokens;
                c.sessions += 1;
                c.requests += s.events;
                c.cost += tokens as f64 * s.events as f64 * price;
            }
            if s.start_prompt > 0 {
                start_sum += s.start_prompt;
                start_n += 1;
            }
            let p = projects
                .entry(s.project.clone().unwrap_or_default())
                .or_default();
            p.0 += 1;
            p.1 += s.start_prompt;
            p.2 += fixed;
            p.3 += fixed as f64 * s.events as f64 * price;
        }
        let mut list: Vec<ContextPart> = parts
            .into_values()
            .map(|mut p| {
                p.tokens /= p.sessions.max(1);
                p
            })
            .collect();
        list.sort_by(|a, b| b.cost.total_cmp(&a.cost));
        // Average tokens of each category per session it appears in.
        let mut cats: Vec<ContextPart> = cats
            .into_values()
            .map(|mut c| {
                c.tokens /= c.sessions.max(1);
                c
            })
            .collect();
        cats.sort_by(|a, b| b.cost.total_cmp(&a.cost));
        let mut projects: Vec<ContextProject> = projects
            .into_iter()
            .filter(|(_, p)| p.0 > 0)
            .map(|(project, (n, start, fixed, cost))| ContextProject {
                project,
                sessions: n,
                start_tokens: start / n,
                fixed_tokens: fixed / n,
                cost,
            })
            .collect();
        projects.sort_by(|a, b| {
            b.cost
                .total_cmp(&a.cost)
                .then(b.start_tokens.cmp(&a.start_tokens))
        });
        projects.truncate(12);
        let cost: f64 = list.iter().map(|p| p.cost).sum();
        let mut tips = Vec::new();
        for p in &list {
            if p.category == "instructions" && p.tokens >= 2_000 {
                tips.push(ContextTip {
                    kind: "trim_file".into(),
                    name: p.name.clone(),
                    tokens: p.tokens,
                    month: p.cost / 2.0 * per_month,
                });
            }
        }
        out.context = ContextWeight {
            start_tokens: if start_n > 0 { start_sum / start_n } else { 0 },
            categories: cats,
            parts: list,
            projects,
            cost,
            month: cost * per_month,
            tips,
        };
    }

    // ---- 2. compactions
    {
        let logs: HashSet<String> = coverage()
            .into_iter()
            .filter(|c| c.compactions)
            .map(|c| c.source)
            .collect();
        let mut c = Compactions::default();
        let mut projects: HashMap<String, CompactionProject> = HashMap::new();
        for (key, s) in &sess {
            if !logs.contains(&key.0) {
                continue;
            }
            c.sessions += 1;
            let project = s.project.clone().unwrap_or_default();
            let p = projects
                .entry(project.clone())
                .or_insert(CompactionProject {
                    project,
                    ..Default::default()
                });
            p.sessions += 1;
            let mut n = 0;
            for m in marks
                .get(key)
                .into_iter()
                .flatten()
                .filter(|m| m.kind == "compact")
            {
                n += 1;
                match m.name.as_str() {
                    "auto" => c.auto += 1,
                    "manual" => c.manual += 1,
                    _ => c.unknown += 1,
                }
                c.tokens += m.value + m.value2;
                let model = s.model.as_deref().unwrap_or_default();
                let cost = m.value as f64 * cache_price(prices, model)
                    + m.value2 as f64 * output_price(prices, model);
                c.cost += cost;
                p.cost += cost;
            }
            p.compactions += n;
            if n > 0 {
                c.compacted_sessions += 1;
                p.compacted_sessions += 1;
            }
        }
        let mut list: Vec<CompactionProject> = projects
            .into_values()
            .filter(|p| p.compactions > 0)
            .collect();
        list.sort_by_key(|p| (std::cmp::Reverse(p.compactions), p.project.clone()));
        list.truncate(10);
        c.projects = list;
        out.compactions = c;
    }

    // ---- 3. losses and 4. health
    {
        // Calls that were refused or cut, by call id.
        let mut refused: HashSet<&str> = HashSet::new();
        let mut cut: HashSet<&str> = HashSet::new();
        for m in marks.values().flatten() {
            match m.kind.as_str() {
                "permission" if m.name == "deny" => {
                    refused.insert(m.detail.as_str());
                }
                "interrupt" if !m.detail.is_empty() => {
                    cut.insert(m.detail.as_str());
                }
                _ => {}
            }
        }
        let mut wanted: HashSet<String> = HashSet::new();
        let mut per_event: HashMap<&str, i64> = HashMap::new();
        for c in calls.values().flatten() {
            if let Some(k) = &c.event_key {
                *per_event.entry(k.as_str()).or_default() += 1;
                if c.is_error
                    || refused.contains(c.call_id.as_str())
                    || cut.contains(c.call_id.as_str())
                {
                    wanted.insert(k.clone());
                }
            }
        }
        let costs = event_costs(conn, &wanted, mode)?;
        let mut l = Losses::default();
        let mut spend_with_calls = 0.0;
        let mut health: Vec<SessionHealth> = Vec::new();
        for (key, s) in &sess {
            let session_calls = calls.get(key).map(Vec::as_slice).unwrap_or_default();
            let session_marks = marks.get(key).map(Vec::as_slice).unwrap_or_default();
            let (api, rate) = errors.get(key).copied().unwrap_or_default();
            l.api_errors += api;
            l.rate_limits += rate;
            if !covered.contains(key.0.as_str()) {
                continue;
            }
            spend_with_calls += s.cost;
            let mut ls = LossSession {
                source: key.0.clone(),
                session_id: key.1.clone(),
                project: s.project.clone(),
                cost: s.cost,
                ..Default::default()
            };
            for c in session_calls {
                let is_refused = refused.contains(c.call_id.as_str());
                let is_cut = cut.contains(c.call_id.as_str());
                if !(c.is_error || is_refused || is_cut) {
                    continue;
                }
                let (cost, model) = c
                    .event_key
                    .as_ref()
                    .and_then(|k| {
                        costs.get(k).map(|(cost, m)| {
                            (
                                cost / *per_event.get(k.as_str()).unwrap_or(&1) as f64,
                                m.clone(),
                            )
                        })
                    })
                    .unwrap_or((0.0, String::new()));
                // The error text is read back with the next request.
                let back = c.result_tokens as f64 * cache_price(prices, &model);
                let lost = cost + back;
                l.tokens += c.result_tokens;
                if is_refused {
                    l.refused_calls += 1;
                    l.refused_cost += lost;
                    ls.refused += 1;
                } else if is_cut {
                    l.interrupted += 1;
                    l.interrupted_cost += lost;
                    ls.interrupted += 1;
                } else {
                    l.failed_calls += 1;
                    l.failed_cost += lost;
                    ls.failed += 1;
                }
                ls.lost += lost;
            }
            let bare_interrupts = session_marks
                .iter()
                .filter(|m| m.kind == "interrupt" && m.detail.is_empty())
                .count() as i64;
            l.interrupted += bare_interrupts;
            ls.interrupted += bare_interrupts;
            if ls.lost > 0.0 {
                l.sessions.push(ls);
            }

            health.extend(health_of(key, s, session_calls, session_marks, api + rate));
        }
        l.cost = l.failed_cost + l.refused_cost + l.interrupted_cost;
        l.share = if spend_with_calls > 0.0 {
            l.cost / spend_with_calls
        } else {
            0.0
        };
        l.sessions.sort_by(|a, b| b.lost.total_cmp(&a.lost));
        l.sessions.truncate(10);
        out.losses = l;

        let mut grades = vec![0i64; 5];
        for h in &health {
            let i = ["A", "B", "C", "D", "F"]
                .iter()
                .position(|g| *g == h.grade)
                .unwrap_or(4);
            grades[i] += 1;
        }
        let average = (!health.is_empty())
            .then(|| health.iter().map(|h| h.score as f64).sum::<f64>() / health.len() as f64);
        // Worst first; among equal scores the more expensive one.
        health.sort_by(|a, b| a.score.cmp(&b.score).then(b.cost.total_cmp(&a.cost)));
        health.retain(|h| h.score < 90);
        health.truncate(15);
        out.health = Health {
            grades,
            average,
            worst: health,
        };
    }

    // ---- 5. permissions
    {
        let call_index: HashMap<&str, &CallRow> = calls
            .values()
            .flatten()
            .map(|c| (c.call_id.as_str(), c))
            .collect();
        let mut tools: HashMap<String, PermissionTool> = HashMap::new();
        let mut p = Permissions::default();
        for m in marks.values().flatten().filter(|m| m.kind == "permission") {
            let call = call_index.get(m.detail.as_str());
            let name = call.map_or_else(|| "unknown".to_string(), |c| c.name.clone());
            let t = tools.entry(name.clone()).or_insert(PermissionTool {
                tool: name,
                ..Default::default()
            });
            let asked = m.value2 == 1;
            match (asked, m.name.as_str()) {
                (true, "allow") => {
                    t.allowed += 1;
                    p.allowed += 1;
                }
                (true, _) => {
                    t.denied += 1;
                    p.denied += 1;
                }
                (false, _) => {
                    t.blocked += 1;
                    p.blocked += 1;
                }
            }
            if asked {
                t.asked += 1;
                p.asked += 1;
                if let Some(start) = call.and_then(|c| c.ts) {
                    let wait = (m.ts - start).clamp(0, 30 * 60_000);
                    t.wait_ms += wait;
                    p.wait_ms += wait;
                }
            }
        }
        let mut list: Vec<PermissionTool> = tools.into_values().collect();
        list.sort_by_key(|t| (std::cmp::Reverse(t.asked + t.blocked), t.tool.clone()));
        let (allow, deny, shell) = suggest(&list);
        p.allow = allow;
        p.deny = deny;
        p.shell_asked = shell;
        list.truncate(15);
        p.tools = list;
        out.permissions = p;
    }

    // ---- 6. unused MCP servers, skills and commands
    {
        let mut items: HashMap<(String, String), UsageItem> = HashMap::new();
        for (key, s) in &sess {
            let price = s.model.as_deref().map_or(0.0, |m| cache_price(prices, m));
            let session_marks = marks.get(key).map(Vec::as_slice).unwrap_or_default();
            let mut loaded: HashSet<(String, String)> = HashSet::new();
            let mut skill_tokens = 0;
            let mut skills: Vec<&str> = Vec::new();
            for m in session_marks {
                match m.kind.as_str() {
                    "ctx" if m.name == "mcp" => {
                        let k = ("mcp".to_string(), server_key(&m.detail));
                        if loaded.insert(k.clone()) {
                            let it = item(&mut items, "mcp", &m.detail);
                            it.loaded += 1;
                            it.tokens += m.value;
                            it.cost += m.value as f64 * s.events as f64 * price;
                        }
                    }
                    "ctx" if m.name == "skills" => skill_tokens = skill_tokens.max(m.value),
                    "skills_listed" => {
                        skills = m.detail.lines().collect();
                    }
                    "skill" => {
                        let it = item(&mut items, "skill", &m.name);
                        it.uses += 1;
                    }
                    "command" => {
                        let it = item(&mut items, "command", &m.name);
                        it.uses += 1;
                    }
                    _ => {}
                }
            }
            if !skills.is_empty() {
                let each = skill_tokens / skills.len() as i64;
                for name in skills {
                    let it = item(&mut items, "skill", name);
                    it.loaded += 1;
                    it.tokens += each;
                    it.cost += each as f64 * s.events as f64 * price;
                }
            }
            for c in calls.get(key).into_iter().flatten() {
                if let Some(server) = mcp_server(&c.name) {
                    let it = item(&mut items, "mcp", &server);
                    it.uses += 1;
                }
            }
        }
        let mut list: Vec<UsageItem> = items
            .into_values()
            .map(|mut i| {
                if i.loaded > 0 {
                    i.tokens /= i.loaded;
                }
                i
            })
            .collect();
        let is_idle = |i: &UsageItem| i.loaded >= 5 && (i.uses as f64) <= i.loaded as f64 / 20.0;
        out.unused.idle = list.iter().filter(|i| is_idle(i)).count() as i64;
        out.unused.idle_cost = list.iter().filter(|i| is_idle(i)).map(|i| i.cost).sum();
        // Idle and expensive first, then by use.
        list.sort_by(|a, b| {
            is_idle(b)
                .cmp(&is_idle(a))
                .then(b.cost.total_cmp(&a.cost))
                .then(b.uses.cmp(&a.uses))
        });
        list.truncate(40);
        out.unused.items = list;
        for p in out
            .unused
            .items
            .iter()
            .filter(|i| i.kind == "mcp" && is_idle(i))
        {
            out.context.tips.push(ContextTip {
                kind: "unused_mcp".into(),
                name: p.name.clone(),
                tokens: p.tokens,
                month: p.cost * per_month,
            });
        }
        if let Some(sk) = out
            .context
            .categories
            .iter()
            .find(|c| c.category == "skills")
        {
            if sk.tokens >= 3_000 {
                out.context.tips.push(ContextTip {
                    kind: "many_skills".into(),
                    name: String::new(),
                    tokens: sk.tokens,
                    month: sk.cost / 2.0 * per_month,
                });
            }
        }
        if out.context.start_tokens >= 30_000 {
            out.context.tips.push(ContextTip {
                kind: "big_start".into(),
                name: String::new(),
                tokens: out.context.start_tokens,
                month: 0.0,
            });
        }
        out.context.tips.sort_by(|a, b| b.month.total_cmp(&a.month));
    }
    Ok(out)
}

/// The health of one session; `None` for sessions too short to judge or without tool calls.
fn health_of(
    key: &Key,
    s: &Sess,
    calls: &[CallRow],
    marks: &[MarkRow],
    api_errors: i64,
) -> Option<SessionHealth> {
    if s.events < 5 || calls.is_empty() {
        return None;
    }
    let (repeats, rereads) = repeats_and_rereads(
        calls
            .iter()
            .map(|c| (c.kind.as_str(), c.hash.as_deref(), c.file.as_deref())),
    );
    let sig = Signals {
        requests: s.events,
        calls: calls.len() as i64,
        repeats,
        rereads,
        compactions: marks.iter().filter(|m| m.kind == "compact").count() as i64,
        failed: calls.iter().filter(|c| c.is_error).count() as i64,
        api_errors,
        interruptions: marks
            .iter()
            .filter(|m| {
                m.kind == "interrupt"
                    || (m.kind == "permission" && m.name == "deny" && m.value2 == 1)
            })
            .count() as i64,
    };
    let (sc, penalties) = score(&sig);
    Some(SessionHealth {
        source: key.0.clone(),
        session_id: key.1.clone(),
        project: s.project.clone(),
        start_ts: s.start_ts,
        cost: s.cost,
        requests: s.events,
        score: sc,
        grade: grade(sc).into(),
        penalties,
    })
}

/// The health grade of one session, for the session drawer.
pub fn session_health(
    conn: &Connection,
    source: &str,
    session: &str,
    mode: CostMode,
) -> Result<Option<SessionHealth>> {
    let sql = format!(
        "SELECT project_name, main_model, events, {}, start_ts FROM session
         WHERE source = ?1 AND session_id = ?2",
        mode.col()
    );
    let row = conn
        .query_row(&sql, [source, session], |r| {
            Ok(Sess {
                project: r.get(0)?,
                model: r.get(1)?,
                events: r.get(2)?,
                cost: r.get(3)?,
                start_ts: r.get(4)?,
                start_prompt: 0,
            })
        })
        .ok();
    let Some(s) = row else { return Ok(None) };
    let key: Key = (source.to_string(), session.to_string());
    let from = s.start_ts;
    let mut one = HashMap::new();
    one.insert(key.clone(), s);
    let calls = calls(conn, &one, from)?;
    let marks = marks(conn, &one, from)?;
    let errors = api_errors(conn, &one, from)?;
    let (api, rate) = errors.get(&key).copied().unwrap_or_default();
    Ok(health_of(
        &key,
        &one[&key],
        calls.get(&key).map(Vec::as_slice).unwrap_or_default(),
        marks.get(&key).map(Vec::as_slice).unwrap_or_default(),
        api + rate,
    ))
}

// ------------------------------------------------------------------------- the session tree

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentNode {
    /// Empty for the main agent; `subagents` when the tool marks subagent requests without
    /// telling them apart.
    pub id: String,
    /// The subagent type (`Explore`, `general-purpose`…), when the log names it.
    pub kind: Option<String>,
    /// Id of the agent that started it; empty for the main agent's children.
    pub parent: Option<String>,
    pub model: Option<String>,
    pub requests: i64,
    pub tokens: i64,
    pub cost: f64,
    pub start_ts: i64,
    pub end_ts: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionTree {
    pub nodes: Vec<AgentNode>,
    pub main_cost: f64,
    pub sub_cost: f64,
    /// True when the tool tells subagents apart.
    pub split: bool,
    pub health: Option<SessionHealth>,
}

/// The main agent and its subagents, each with its requests, tokens, cost, time and model.
pub fn session_tree(
    conn: &Connection,
    source: &str,
    session: &str,
    mode: CostMode,
) -> Result<SessionTree> {
    let col = match mode {
        CostMode::Api => "COALESCE(e.cost_api, 0)",
        CostMode::Reported => "COALESCE(e.cost_reported, 0)",
        CostMode::Best => "COALESCE(e.cost_reported, e.cost_api, 0)",
    };
    let sql = format!(
        "SELECT CASE WHEN a.agent IS NOT NULL THEN a.agent WHEN e.is_subagent = 1 THEN 'subagents' ELSE '' END AS node,
                e.model, count(*), sum(e.input + e.output + e.reasoning + e.cache_read + e.cache_write_5m + e.cache_write_1h),
                sum({col}), min(e.ts), max(e.ts)
         FROM usage_event e LEFT JOIN event_agent a ON a.event_key = e.dedup_key
         WHERE e.source = ?1 AND e.session_id = ?2
         GROUP BY node, e.model"
    );
    let mut st = conn.prepare(&sql)?;
    let mut q = st.query([source, session])?;
    let mut nodes: HashMap<String, (AgentNode, i64)> = HashMap::new();
    while let Some(r) = q.next()? {
        let id: String = r.get(0)?;
        let model: String = r.get(1)?;
        let n: i64 = r.get(2)?;
        let e = nodes.entry(id.clone()).or_insert_with(|| {
            (
                AgentNode {
                    id,
                    start_ts: i64::MAX,
                    ..Default::default()
                },
                0,
            )
        });
        e.0.requests += n;
        e.0.tokens += r.get::<_, i64>(3)?;
        e.0.cost += r.get::<_, f64>(4)?;
        e.0.start_ts = e.0.start_ts.min(r.get(5)?);
        e.0.end_ts = e.0.end_ts.max(r.get(6)?);
        if n > e.1 {
            e.1 = n;
            e.0.model = Some(model);
        }
    }
    // Types and parents from the start marks.
    let mut types: HashMap<String, String> = HashMap::new();
    let mut spawns: Vec<(String, String, String)> = Vec::new();
    {
        let mut st = conn.prepare(
            "SELECT kind, name, detail, agent FROM session_mark
             WHERE source = ?1 AND session_id = ?2 AND kind IN ('task', 'spawn')",
        )?;
        let mut q = st.query([source, session])?;
        while let Some(r) = q.next()? {
            let kind: String = r.get(0)?;
            let name: String = r.get(1)?;
            let detail: String = r.get(2)?;
            let agent: String = r.get(3)?;
            if kind == "task" {
                types.insert(detail, name);
            } else {
                spawns.push((name, detail, agent));
            }
        }
    }
    for (child, call, parent) in spawns {
        if let Some((n, _)) = nodes.get_mut(&child) {
            n.kind = types.get(&call).cloned();
            n.parent = Some(parent);
        }
    }
    let mut list: Vec<AgentNode> = nodes.into_values().map(|(n, _)| n).collect();
    for n in &mut list {
        if !n.id.is_empty() && n.parent.is_none() {
            n.parent = Some(String::new());
        }
    }
    list.sort_by_key(|n| (!n.id.is_empty(), n.start_ts, n.id.clone()));
    let main_cost = list
        .iter()
        .filter(|n| n.id.is_empty())
        .map(|n| n.cost)
        .sum();
    let sub_cost = list
        .iter()
        .filter(|n| !n.id.is_empty())
        .map(|n| n.cost)
        .sum();
    let split = list.iter().any(|n| !n.id.is_empty() && n.id != "subagents");
    Ok(SessionTree {
        nodes: list,
        main_cost,
        sub_cost,
        split,
        health: None,
    })
}

#[cfg(test)]
mod tests;
