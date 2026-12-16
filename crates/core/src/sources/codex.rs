//! Codex CLI rollouts (`$CODEX_HOME/{sessions,archived_sessions}/**/rollout-*.jsonl[.zst]`).
//!
//! Accounting rules ported from Tokscale `crates/tokscale-core/src/sessions/codex.rs` (MIT):
//! `last_token_usage` is the per-response increment, the cumulative total only guards
//! monotonicity and forms the dedup key, stale out-of-order snapshots are skipped, forked
//! child rollouts skip their replayed parent history, and compaction requests that only
//! appear as `token_usage_record` are counted. See `docs/data-sources.md`.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Source;
use crate::agents;
use crate::env::Env;
use crate::merge::dedup_in_place;
use crate::model::{
    ApiError, FileCursor, LimitSnapshot, Mark, ParseOutput, SourceId, Timing, Tokens, ToolCall,
    ToolResult, UsageEvent,
};
use crate::util;

pub const ID: SourceId = "codex";
const PARSER_VERSION: u32 = 5;

pub struct Codex;

pub fn codex_home(env: &Env) -> PathBuf {
    if !env.is_wsl {
        if let Some(h) = env.var("CODEX_HOME") {
            return crate::env::expand_tilde(env, h);
        }
    }
    env.home.join(".codex")
}

impl Source for Codex {
    fn id(&self) -> SourceId {
        ID
    }
    fn display_name(&self) -> &'static str {
        "Codex CLI"
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        let h = codex_home(env);
        vec![h.join("sessions"), h.join("archived_sessions")]
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["**/*.jsonl".into(), "**/*.jsonl.zst".into()]
    }
    fn parser_version(&self) -> u32 {
        PARSER_VERSION
    }
    fn subscription_billed(&self) -> bool {
        true
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        parse(path, prev)
    }
}

/// The four counters Codex reports; cached ⊂ input and reasoning ⊂ output.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    pub input: i64,
    pub output: i64,
    pub cached: i64,
    pub reasoning: i64,
}

impl Totals {
    fn from_usage(u: &Value) -> Option<Self> {
        let has = [
            "input_tokens",
            "output_tokens",
            "cached_input_tokens",
            "cache_read_input_tokens",
            "reasoning_output_tokens",
        ]
        .iter()
        .any(|k| u.get(*k).is_some_and(|v| !v.is_null()));
        if !has {
            return None;
        }
        Some(Self {
            input: util::json_u(u.get("input_tokens")),
            output: util::json_u(u.get("output_tokens")),
            cached: util::json_u(u.get("cached_input_tokens"))
                .max(util::json_u(u.get("cache_read_input_tokens"))),
            reasoning: util::json_u(u.get("reasoning_output_tokens")),
        })
    }

    fn delta_from(self, prev: Self) -> Option<Self> {
        if self.input < prev.input
            || self.output < prev.output
            || self.cached < prev.cached
            || self.reasoning < prev.reasoning
        {
            return None;
        }
        Some(Self {
            input: self.input - prev.input,
            output: self.output - prev.output,
            cached: self.cached - prev.cached,
            reasoning: self.reasoning - prev.reasoning,
        })
    }

    fn total(self) -> i64 {
        self.input + self.output + self.cached + self.reasoning
    }

    fn add(self, o: Self) -> Self {
        Self {
            input: self.input + o.input,
            output: self.output + o.output,
            cached: self.cached + o.cached,
            reasoning: self.reasoning + o.reasoning,
        }
    }

    fn is_within(self, b: Self) -> bool {
        self.input <= b.input
            && self.output <= b.output
            && self.cached <= b.cached
            && self.reasoning <= b.reasoning
    }

    /// A cumulative total that regressed by about one recent increment is a stale snapshot
    /// that arrived out of order, not a reset.
    fn looks_like_stale_regression(self, prev: Self, last: Self) -> bool {
        let (p, c, l) = (prev.total(), self.total(), last.total());
        if p <= 0 || c <= 0 || l <= 0 {
            return false;
        }
        c * 100 >= p * 98 || c + l * 2 >= p
    }

    /// Split the subsets out so nothing is billed twice.
    pub fn into_tokens(self) -> Tokens {
        let cached = self.cached.min(self.input).max(0);
        let reasoning = self.reasoning.max(0).min(self.output.max(0));
        Tokens {
            input: (self.input - cached).max(0),
            output: (self.output - reasoning).max(0),
            reasoning,
            cache_read: cached,
            cache_write_5m: 0,
            cache_write_1h: 0,
        }
    }

    fn same_response(self, o: Self) -> bool {
        self.input == o.input && self.output == o.output
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
struct PendingRecord {
    usage: Totals,
    ts: i64,
    model: Option<String>,
    response_id: Option<String>,
    after_compacted: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct State {
    session: Option<String>,
    cwd: Option<String>,
    model: Option<String>,
    prev: Option<Totals>,
    fork_waiting: bool,
    fork_child: Option<String>,
    fork_replay: Option<String>,
    inherited: Option<Totals>,
    pending: Option<PendingRecord>,
    ordinal: u64,
    /// When the latest input (a user message or a tool output) was written.
    #[serde(default)]
    last_input: Option<i64>,
    /// First output written after that input.
    #[serde(default)]
    first_output: Option<i64>,
    /// A subagent thread: its user messages come from the parent agent, not the user.
    #[serde(default)]
    subagent: bool,
}

fn rollout_thread_id(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy();
    let stem = name.trim_end_matches(".zst").trim_end_matches(".jsonl");
    let stem = stem.strip_prefix("rollout-").unwrap_or(stem);
    // rollout-2025-01-10T10-00-00-<uuid>: the uuid is the last 36 chars.
    (stem.len() >= 36).then(|| stem[stem.len() - 36..].to_string())
}

fn forked_from(payload: &Value) -> Option<String> {
    util::json_str(payload.get("forked_from_id"))
        .or_else(|| {
            util::json_str(
                payload
                    .get("source")
                    .and_then(|s| s.get("subagent"))
                    .and_then(|s| s.get("thread_spawn"))
                    .and_then(|s| s.get("parent_thread_id")),
            )
        })
        .map(str::to_string)
}

/// Millisecond prefix of a UUID v7 (`None` for other versions).
fn uuid_v7_ms(id: &str) -> Option<i64> {
    let hex: String = id.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || hex.as_bytes()[12] != b'7' {
        return None;
    }
    i64::from_str_radix(&hex[..12], 16).ok()
}

/// Whether a `turn_context` belongs to the forked child itself (not its replayed parent).
fn turn_is_own(state: &State, turn_id: Option<&str>) -> bool {
    if state.fork_replay.is_none() {
        return true;
    }
    match (
        turn_id.and_then(uuid_v7_ms),
        state.fork_child.as_deref().and_then(uuid_v7_ms),
    ) {
        (Some(t), Some(c)) => t >= c,
        _ => false,
    }
}

fn window_name(minutes: Option<i64>, fallback: &str) -> String {
    match minutes {
        Some(300) => "5h".into(),
        Some(10080) => "weekly".into(),
        Some(m) if m > 0 => format!("{m}m"),
        _ => fallback.into(),
    }
}

fn rate_limits(payload: &Value, ts: i64) -> Vec<LimitSnapshot> {
    let Some(rl) = payload.get("rate_limits").filter(|v| v.is_object()) else {
        return Vec::new();
    };
    let plan = util::json_str(rl.get("plan_type")).map(str::to_string);
    let mut out = Vec::new();
    for (slot, fallback) in [("primary", "5h"), ("secondary", "weekly")] {
        let Some(w) = rl.get(slot).filter(|v| v.is_object()) else {
            continue;
        };
        let minutes = util::json_i64(w.get("window_minutes"));
        let resets_at = util::json_i64(w.get("resets_at"))
            .map(|s| if s < 100_000_000_000 { s * 1000 } else { s })
            .or_else(|| util::json_i64(w.get("resets_in_seconds")).map(|s| ts + s * 1000));
        out.push(LimitSnapshot {
            tool: ID.into(),
            window: window_name(minutes, fallback),
            used_percent: util::json_f64(w.get("used_percent")),
            window_minutes: minutes,
            resets_at,
            observed_at: ts,
            is_estimate: false,
            origin: "codex_log".into(),
            plan: plan.clone(),
        });
    }
    out
}

struct Ctx<'a> {
    out: &'a mut ParseOutput,
    events: &'a mut Vec<UsageEvent>,
    fallback_session: &'a str,
    /// Tool calls since the last response was counted: they belong to the next one.
    calls: Vec<ToolCall>,
}

/// The file an `apply_patch` input works on: its first `*** Update/Add/Delete File:` line.
fn patch_path(input: &str) -> Option<String> {
    input.lines().find_map(|l| {
        ["*** Update File: ", "*** Add File: ", "*** Delete File: "]
            .iter()
            .find_map(|p| l.strip_prefix(p))
            .map(|p| p.trim().replace('\\', "/"))
            .filter(|p| !p.is_empty() && p.len() < 1024)
    })
}

fn session_of(state: &State, ctx: &Ctx) -> String {
    state
        .session
        .clone()
        .unwrap_or_else(|| ctx.fallback_session.to_string())
}

/// Tool calls, tool outputs, errors and inputs, for the agent activity.
fn activity_line(
    payload: &Value,
    ty: &str,
    ptype: &str,
    ts: Option<i64>,
    raw: &[u8],
    state: &mut State,
    ctx: &mut Ctx,
) {
    match (ty, ptype) {
        (
            "response_item",
            "function_call" | "custom_tool_call" | "local_shell_call" | "web_search_call",
        ) => {
            let Some(ts) = ts else { return };
            state.first_output.get_or_insert(ts);
            let name = match ptype {
                "local_shell_call" => "local_shell",
                "web_search_call" => "web_search",
                _ => util::json_str(payload.get("name")).unwrap_or("unknown"),
            }
            .to_string();
            let call_id = util::json_str(payload.get("call_id"))
                .or_else(|| util::json_str(payload.get("id")))
                .map(str::to_string)
                .unwrap_or_else(|| format!("{}:{ts}:{}", session_of(state, ctx), ctx.calls.len()));
            let kind = agents::action_kind(&name);
            // `arguments` is a JSON string, `input` (custom tools) plain text: neither is kept.
            let raw_input = util::json_str(payload.get("arguments"))
                .or_else(|| util::json_str(payload.get("input")))
                .unwrap_or("");
            let file_path = if name == "apply_patch" {
                patch_path(raw_input)
            } else {
                let v: Value = serde_json::from_str(raw_input).unwrap_or(Value::Null);
                agents::target_path(kind, &v)
            };
            ctx.calls.push(ToolCall {
                source: ID.into(),
                call_id,
                session_id: Some(session_of(state, ctx)),
                event_key: None,
                ts,
                kind: kind.into(),
                file_path,
                input_hash: Some(agents::input_hash(&name, raw_input.as_bytes())),
                name,
            });
        }
        ("response_item", "function_call_output" | "custom_tool_call_output") => {
            if let Some(ts) = ts {
                state.last_input = Some(ts);
                state.first_output = None;
            }
            let Some(id) = util::json_str(payload.get("call_id")) else {
                return;
            };
            let out = payload.get("output");
            let len = match out {
                Some(Value::String(s)) => s.len(),
                Some(v) => v.to_string().len(),
                None => 0,
            };
            ctx.out.activity.results.push(ToolResult {
                source: ID.into(),
                call_id: id.to_string(),
                tokens: agents::tokens_of_len(len),
                is_error: false,
            });
        }
        ("response_item", "message" | "reasoning") => {
            if let Some(ts) = ts {
                if util::json_str(payload.get("role")) == Some("user") {
                    state.last_input = Some(ts);
                    state.first_output = None;
                } else {
                    state.first_output.get_or_insert(ts);
                }
            }
        }
        ("event_msg", "user_message") => {
            if let Some(ts) = ts {
                state.last_input = Some(ts);
                state.first_output = None;
                // Something the user typed: only its time is kept.
                if !state.subagent {
                    ctx.out.activity.marks.push(Mark {
                        source: ID.into(),
                        session_id: session_of(state, ctx),
                        ts,
                        kind: "prompt".into(),
                        ..Default::default()
                    });
                }
            }
        }
        // Session moments: a compaction, an interrupted turn, and the size of the instructions
        // (AGENTS.md and the user's own) sent with every request.
        ("compacted", _)
        | ("event_msg", "context_compacted")
        | ("event_msg", "turn_aborted")
        | ("session_meta", _) => {
            let Some(ts) = ts else { return };
            let base = Mark {
                source: ID.into(),
                session_id: session_of(state, ctx),
                ts,
                ..Default::default()
            };
            let mark = match (ty, ptype) {
                ("session_meta", _) => util::json_str(payload.get("instructions"))
                    .filter(|i| !i.is_empty())
                    .map(|i| Mark {
                        kind: "ctx".into(),
                        name: "instructions".into(),
                        detail: Some("AGENTS.md".into()),
                        value: agents::tokens_of_len(i.len()),
                        session_id: util::json_str(payload.get("id"))
                            .map_or(base.session_id.clone(), str::to_string),
                        ..base.clone()
                    }),
                ("event_msg", "turn_aborted") => Some(Mark {
                    kind: "interrupt".into(),
                    ..base.clone()
                }),
                // `compacted` and `context_compacted` describe the same compaction.
                ("compacted", _) => Some(Mark {
                    kind: "compact".into(),
                    // Codex does not say whether it compacted on its own or on `/compact`.
                    name: "unknown".into(),
                    ..base.clone()
                }),
                _ => None,
            };
            ctx.out.activity.marks.extend(mark);
        }
        ("event_msg", "error" | "stream_error") => {
            if let Some(ts) = ts {
                ctx.out.activity.errors.push(ApiError {
                    source: ID.into(),
                    session_id: Some(session_of(state, ctx)),
                    ts,
                    kind: agents::error_kind(raw).into(),
                });
            }
        }
        _ => {}
    }
}

fn emit(
    ctx: &mut Ctx,
    state: &mut State,
    key: String,
    usage: Totals,
    ts: i64,
    model: Option<&str>,
) {
    let tokens = usage.into_tokens();
    if tokens.is_zero() {
        ctx.out.skipped.zero_tokens += 1;
        return;
    }
    for mut c in ctx.calls.drain(..) {
        c.event_key = Some(key.clone());
        ctx.out.activity.calls.push(c);
    }
    if let Some(start) = state.last_input.filter(|s| *s <= ts) {
        let first = state
            .first_output
            .filter(|f| *f >= start && *f <= ts)
            .unwrap_or(ts);
        ctx.out.activity.timings.push(Timing {
            event_key: key.clone(),
            first_ms: first - start,
            last_ms: ts - start,
        });
    }
    state.last_input = None;
    state.first_output = None;
    let model = model.or(state.model.as_deref()).unwrap_or("unknown");
    let mut ev = UsageEvent::new(ID, key, model, ts);
    ev.tokens = tokens;
    ev.session_id = Some(
        state
            .session
            .clone()
            .unwrap_or_else(|| ctx.fallback_session.to_string()),
    );
    ev.project_path = state.cwd.as_deref().and_then(super::normalize_project);
    ev.provider = super::infer_provider(model).or(Some("openai".into()));
    ctx.events.push(ev);
}

fn emit_pending(ctx: &mut Ctx, state: &mut State) {
    if let Some(rec) = state.pending.take() {
        let session = state
            .session
            .clone()
            .unwrap_or_else(|| ctx.fallback_session.to_string());
        let key = match &rec.response_id {
            Some(r) => format!("codex:record:{session}:{r}"),
            None => format!(
                "codex:record:{session}:{}:{}:{}:{}",
                rec.ts, rec.usage.input, rec.usage.output, rec.usage.cached
            ),
        };
        emit(ctx, state, key, rec.usage, rec.ts, rec.model.as_deref());
    }
}

fn handle_line(raw: &[u8], state: &mut State, ctx: &mut Ctx) {
    let v: Value = match serde_json::from_slice(raw) {
        Ok(v) => v,
        Err(_) => {
            ctx.out.skipped.malformed += 1;
            return;
        }
    };
    let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
    let ts = util::json_ts(v.get("timestamp"));
    let null = Value::Null;
    let payload = v.get("payload").unwrap_or(&null);
    let ptype = payload.get("type").and_then(Value::as_str).unwrap_or("");

    // Forked children replay their parent's history first: skip it until the child's own turn.
    if state.fork_waiting {
        match ty {
            "turn_context" if turn_is_own(state, util::json_str(payload.get("turn_id"))) => {
                state.fork_waiting = false;
                state.fork_replay = None;
                if let Some(c) = state.fork_child.clone() {
                    state.session = Some(c);
                }
                state.model = util::json_str(payload.get("model"))
                    .map(str::to_string)
                    .or(state.model.take());
                if let Some(c) = util::json_str(payload.get("cwd")) {
                    state.cwd = Some(c.to_string());
                }
                return;
            }
            "session_meta" => {
                if let Some(id) = util::json_str(payload.get("id")) {
                    if state.fork_child.as_deref().is_some_and(|c| c != id) {
                        state.fork_replay = Some(id.to_string());
                    }
                }
                return;
            }
            "event_msg" if ptype == "token_count" => {
                if let Some(t) = payload
                    .get("info")
                    .and_then(|i| i.get("total_token_usage"))
                    .and_then(Totals::from_usage)
                {
                    state.prev = Some(t);
                    state.inherited = Some(t);
                }
                return;
            }
            _ => return,
        }
    }

    if ty == "session_meta"
        && payload
            .get("source")
            .and_then(|s| s.get("subagent"))
            .is_some()
    {
        state.subagent = true;
    }
    activity_line(payload, ty, ptype, ts, raw, state, ctx);
    match ty {
        "session_meta" => {
            if let Some(id) = util::json_str(payload.get("id")) {
                state.session = Some(id.to_string());
            }
            if let Some(c) = util::json_str(payload.get("cwd")) {
                state.cwd = Some(c.to_string());
            }
            if forked_from(payload).is_some() {
                let id = util::json_str(payload.get("id")).map(str::to_string);
                let repeated = id.is_some() && state.fork_child == id;
                if !repeated {
                    state.fork_child = id;
                    state.fork_waiting = true;
                    state.fork_replay = None;
                    state.inherited = None;
                }
            }
        }
        "turn_context" => {
            emit_pending(ctx, state);
            if let Some(m) = util::json_str(payload.get("model")) {
                state.model = Some(m.to_string());
            }
            if let Some(c) = util::json_str(payload.get("cwd")) {
                state.cwd = Some(c.to_string());
            }
        }
        "compacted" => {
            if let Some(p) = state.pending.as_mut() {
                p.after_compacted = true;
            }
        }
        "token_usage_record" | "response_item"
            if ty == "token_usage_record" || ptype == "token_usage_record" =>
        {
            // A second record while one is pending: the first one was never confirmed.
            emit_pending(ctx, state);
            if let Some(u) = payload.get("usage").and_then(Totals::from_usage) {
                let thread = util::json_str(payload.get("thread_id"));
                let own = thread.is_none() || thread == state.session.as_deref();
                if own {
                    state.pending = Some(PendingRecord {
                        usage: u,
                        ts: ts.unwrap_or(0),
                        model: util::json_str(payload.get("model")).map(str::to_string),
                        response_id: util::json_str(payload.get("response_id")).map(str::to_string),
                        after_compacted: false,
                    });
                }
            }
        }
        "event_msg" if ptype == "token_count" => {
            let Some(ts) = ts else {
                ctx.out.skipped.other += 1;
                return;
            };
            ctx.out.limits.extend(rate_limits(payload, ts));
            let Some(info) = payload.get("info").filter(|i| i.is_object()) else {
                return;
            };
            if let Some(m) =
                util::json_str(info.get("model")).or_else(|| util::json_str(payload.get("model")))
            {
                state.model = Some(m.to_string());
            }
            let total = info.get("total_token_usage").and_then(Totals::from_usage);
            let last = info.get("last_token_usage").and_then(Totals::from_usage);
            state.ordinal += 1;

            // Snapshots still inside the inherited fork baseline are replayed parent history.
            if let (Some(t), Some(b)) = (total, state.inherited) {
                if t.is_within(b) {
                    state.pending = None;
                    return;
                }
            }
            state.inherited = None;

            let emitted = match (total, last, state.prev) {
                (Some(t), Some(l), Some(p)) => {
                    if t == p || (t.delta_from(p).is_none() && t.looks_like_stale_regression(p, l))
                    {
                        if t != p {
                            ctx.out.skipped.duplicate += 1;
                        }
                        None
                    } else {
                        Some((l, Some(t)))
                    }
                }
                (Some(t), Some(l), None) => Some((l, Some(t))),
                (Some(t), None, Some(p)) => {
                    if t == p {
                        None
                    } else if let Some(d) = t.delta_from(p) {
                        Some((d, Some(t)))
                    } else {
                        state.prev = Some(t);
                        None
                    }
                }
                (Some(t), None, None) => Some((t, Some(t))),
                (None, Some(l), Some(p)) => Some((l, Some(p.add(l)))),
                (None, Some(l), None) => Some((l, None)),
                (None, None, _) => None,
            }
            .filter(|(u, _)| !u.into_tokens().is_zero());

            let Some((usage, next)) = emitted else {
                if state.pending.as_ref().is_some_and(|p| p.after_compacted) {
                    emit_pending(ctx, state);
                }
                return;
            };
            state.prev = next;
            // Settle a pending usage record against this report.
            if let Some(p) = state.pending.take() {
                if p.after_compacted && !p.usage.same_response(usage) {
                    state.pending = Some(p);
                    emit_pending(ctx, state);
                }
            }
            let session = state
                .session
                .clone()
                .unwrap_or_else(|| ctx.fallback_session.to_string());
            let model = state.model.clone().unwrap_or_else(|| "unknown".into());
            let key = match next {
                Some(t) => format!(
                    "codex:{session}:{model}:{}:{}:{}:{}",
                    t.input, t.output, t.cached, t.reasoning
                ),
                None => format!(
                    "codex:{session}:{ts}:{}:{}:{}",
                    usage.input, usage.output, state.ordinal
                ),
            };
            emit(ctx, state, key, usage, ts, None);
        }
        _ => {}
    }
}

fn parse(path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
    let is_zst = path.to_string_lossy().ends_with(".zst");
    let resume = if is_zst {
        None
    } else {
        util::resume_offset(path, prev)
    };
    if is_zst && util::whole_file_unchanged(path, prev) {
        return Ok(ParseOutput {
            cursor: prev.cloned().unwrap_or_default(),
            ..Default::default()
        });
    }
    let mut state: State = match (resume, prev) {
        (Some(_), Some(p)) => serde_json::from_value(p.state.clone()).unwrap_or_default(),
        _ => State::default(),
    };
    let fallback = rollout_thread_id(path).unwrap_or_else(|| {
        path.file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    });
    let mut out = ParseOutput {
        full_reparse: resume.is_none(),
        ..Default::default()
    };
    let mut events = Vec::new();
    let consumed;
    {
        let mut ctx = Ctx {
            out: &mut out,
            events: &mut events,
            fallback_session: &fallback,
            calls: Vec::new(),
        };
        if is_zst {
            util::read_zst_lines(path, |l| handle_line(l, &mut state, &mut ctx))?;
            consumed = 0;
        } else {
            consumed = util::read_lines_from(path, resume.unwrap_or(0), |l| {
                handle_line(l, &mut state, &mut ctx)
            })?;
        }
        // Calls whose response was not counted (yet): kept without a request.
        let rest = std::mem::take(&mut ctx.calls);
        ctx.out.activity.calls.extend(rest);
    }
    // Keep only the most recent snapshot per window from this batch.
    let mut latest: std::collections::HashMap<String, LimitSnapshot> =
        std::collections::HashMap::new();
    for l in out.limits.drain(..) {
        match latest.get(&l.window) {
            Some(e) if e.observed_at > l.observed_at => {}
            _ => {
                latest.insert(l.window.clone(), l);
            }
        }
    }
    out.limits = latest.into_values().collect();
    let (events, dups) = dedup_in_place(events);
    out.skipped.duplicate += dups;
    out.events = events;
    out.cursor = if is_zst {
        util::whole_file_cursor(path)
    } else {
        util::text_cursor(path, consumed, serde_json::to_value(&state)?)
    };
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::test_util::{fixture, temp_copy};
    use std::io::Write;

    fn total(evs: &[UsageEvent]) -> Tokens {
        let mut t = Tokens::default();
        for e in evs {
            t.add(&e.tokens);
        }
        t
    }

    #[test]
    fn compactions_interruptions_and_instructions_are_marks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("rollout-2026-01-05T10-00-00-0194a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a99.jsonl");
        let lines = [
            r#"{"timestamp":"2026-01-05T10:00:00.000Z","type":"session_meta","payload":{"id":"0194a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a99","cwd":"/home/demo/api","instructions":"REDACTEDREDACTEDREDACTEDREDACTED"}}"#,
            r#"{"timestamp":"2026-01-05T10:01:00.000Z","type":"compacted","payload":{"message":"REDACTED"}}"#,
            r#"{"timestamp":"2026-01-05T10:02:00.000Z","type":"event_msg","payload":{"type":"turn_aborted","reason":"interrupted"}}"#,
            r#"{"timestamp":"2026-01-05T10:03:00.000Z","type":"event_msg","payload":{"type":"user_message","message":"REDACTED"}}"#,
        ];
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        let out = parse(&path, None).unwrap();
        let kinds: Vec<(&str, &str)> = out
            .activity
            .marks
            .iter()
            .map(|m| (m.kind.as_str(), m.name.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                ("ctx", "instructions"),
                ("compact", "unknown"),
                ("interrupt", ""),
                ("prompt", "")
            ]
        );
        let ctx = &out.activity.marks[0];
        assert_eq!(ctx.session_id, "0194a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a99");
        assert_eq!(ctx.value, crate::agents::tokens_of_len(32));
    }

    #[test]
    fn tool_calls_outputs_errors_and_timings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("rollout-2025-01-10T10-00-00-0194a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a77.jsonl");
        let tc = |ts: &str, total: i64| {
            format!(
                r#"{{"timestamp":"{ts}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":{total},"cached_input_tokens":0,"output_tokens":10,"reasoning_output_tokens":0,"total_tokens":{t2}}},"last_token_usage":{{"input_tokens":100,"cached_input_tokens":0,"output_tokens":10,"reasoning_output_tokens":0,"total_tokens":110}}}}}}}}"#,
                t2 = total + 10
            )
        };
        let lines = [
            r#"{"timestamp":"2025-01-10T10:00:00.000Z","type":"session_meta","payload":{"id":"0194a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a77","cwd":"/home/demo/api"}}"#.to_string(),
            r#"{"timestamp":"2025-01-10T10:00:00.000Z","type":"turn_context","payload":{"model":"gpt-5-codex","cwd":"/home/demo/api"}}"#.to_string(),
            r#"{"timestamp":"2025-01-10T10:00:01.000Z","type":"event_msg","payload":{"type":"user_message","message":"REDACTED"}}"#.to_string(),
            r#"{"timestamp":"2025-01-10T10:00:03.000Z","type":"response_item","payload":{"type":"reasoning","summary":[]}}"#.to_string(),
            r#"{"timestamp":"2025-01-10T10:00:04.000Z","type":"response_item","payload":{"type":"function_call","name":"shell","arguments":"{\"command\":[\"bash\",\"-lc\",\"REDACTED\"]}","call_id":"call_1"}}"#.to_string(),
            tc("2025-01-10T10:00:05.000Z", 100),
            r#"{"timestamp":"2025-01-10T10:00:06.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"call_1","output":"REDACTEDREDACTED"}}"#.to_string(),
            r#"{"timestamp":"2025-01-10T10:00:08.000Z","type":"response_item","payload":{"type":"custom_tool_call","name":"apply_patch","input":"*** Begin Patch\n*** Update File: src/lib.rs\n@@\n-REDACTED\n+REDACTED\n*** End Patch","call_id":"call_2"}}"#.to_string(),
            tc("2025-01-10T10:00:09.000Z", 200),
            r#"{"timestamp":"2025-01-10T10:00:10.000Z","type":"event_msg","payload":{"type":"stream_error","message":"stream disconnected: 429 Too Many Requests"}}"#.to_string(),
        ];
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        let out = parse(&path, None).unwrap();
        let a = &out.activity;
        assert_eq!(out.events.len(), 2);
        let calls: Vec<(&str, &str, Option<&str>)> = a
            .calls
            .iter()
            .map(|c| (c.name.as_str(), c.kind.as_str(), c.file_path.as_deref()))
            .collect();
        assert_eq!(
            calls,
            [
                ("shell", "command", None),
                ("apply_patch", "edit", Some("src/lib.rs"))
            ]
        );
        assert_eq!(
            a.calls[0].event_key.as_deref(),
            Some(out.events[0].dedup_key.as_str())
        );
        assert_eq!(
            a.calls[1].event_key.as_deref(),
            Some(out.events[1].dedup_key.as_str())
        );
        assert_eq!(a.results.len(), 1);
        assert_eq!(a.results[0].tokens, 4);
        assert_eq!(a.errors.len(), 1);
        assert_eq!(a.errors[0].kind, "rate_limit");
        // First response: input at :01, first output at :03, counted at :05.
        assert_eq!((a.timings[0].first_ms, a.timings[0].last_ms), (2000, 4000));
        // Second: the tool output at :06 is the input, the call at :08, counted at :09.
        assert_eq!((a.timings[1].first_ms, a.timings[1].last_ms), (2000, 3000));
        assert!(!format!("{a:?}").contains("REDACTED"));
    }

    #[test]
    fn splits_subsets_and_counts_last_usage() {
        let out = parse(&fixture("codex/sessions/2025/01/10/rollout-2025-01-10T10-00-00-0194a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.jsonl"), None).unwrap();
        assert_eq!(out.events.len(), 3, "{:?}", out.events);
        let e = &out.events[0];
        assert_eq!(e.model_raw, "gpt-5-codex");
        assert_eq!(e.project_path.as_deref(), Some("/home/demo/api"));
        assert_eq!(
            e.session_id.as_deref(),
            Some("0194a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b")
        );
        // input 1000 (cached 600) → input 400 + cache_read 600; output 300 (reasoning 100).
        assert_eq!(
            e.tokens,
            Tokens {
                input: 400,
                output: 200,
                reasoning: 100,
                cache_read: 600,
                cache_write_5m: 0,
                cache_write_1h: 0
            }
        );
        // The stale out-of-order snapshot and the repeated total add nothing.
        let t = total(&out.events);
        assert_eq!(t.input + t.cache_read, 1000 + 2000 + 500);
        assert_eq!(t.output + t.reasoning, 300 + 400 + 50);
        // Rate limits: latest per window.
        let five = out.limits.iter().find(|l| l.window == "5h").unwrap();
        assert_eq!(five.used_percent, Some(48.0));
        assert_eq!(five.resets_at, Some(1_736_510_000_000));
        assert_eq!(five.plan.as_deref(), Some("pro"));
        assert!(out
            .limits
            .iter()
            .any(|l| l.window == "weekly" && l.used_percent == Some(21.0)));
    }

    #[test]
    fn archived_copy_has_identical_keys() {
        let src = fixture("codex/sessions/2025/01/10/rollout-2025-01-10T10-00-00-0194a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.jsonl");
        let a = parse(&src, None).unwrap();
        // The archived copy is the same rollout, zstd-compressed, in another folder.
        let dir = tempfile::tempdir().unwrap();
        let zst = dir
            .path()
            .join("rollout-2025-01-10T10-00-00-0194a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.jsonl.zst");
        let raw = std::fs::read(&src).unwrap();
        std::fs::write(&zst, zstd::encode_all(&raw[..], 3).unwrap()).unwrap();
        let b = parse(&zst, None).unwrap();
        // Unchanged archive is not re-read.
        let again = parse(&zst, Some(&b.cursor)).unwrap();
        assert!(again.events.is_empty());
        let ka: Vec<_> = a.events.iter().map(|e| &e.dedup_key).collect();
        let kb: Vec<_> = b.events.iter().map(|e| &e.dedup_key).collect();
        assert_eq!(ka, kb);
    }

    #[test]
    fn forked_child_skips_replayed_parent_history() {
        let out = parse(&fixture("codex/sessions/2025/01/11/rollout-2025-01-11T09-00-00-0194a5c0-0000-7000-8000-000000000002.jsonl"), None).unwrap();
        assert_eq!(out.events.len(), 1, "{:?}", out.events);
        let e = &out.events[0];
        assert_eq!(
            e.session_id.as_deref(),
            Some("0194a5c0-0000-7000-8000-000000000002")
        );
        assert_eq!(e.tokens.input + e.tokens.cache_read, 700);
    }

    #[test]
    fn compaction_record_is_counted_once() {
        let out = parse(&fixture("codex/sessions/2025/01/12/rollout-2025-01-12T09-00-00-0194aaaa-0000-7000-8000-000000000003.jsonl"), None).unwrap();
        // Response 1 (record confirmed by its token_count) + compaction record + response 2.
        assert_eq!(out.events.len(), 3, "{:?}", out.events);
        assert!(out
            .events
            .iter()
            .any(|e| e.dedup_key.starts_with("codex:record:")
                && e.tokens.input + e.tokens.cache_read == 5000));
    }

    #[test]
    fn incremental_append() {
        let (_d, p) = temp_copy("codex/sessions/2025/01/10/rollout-2025-01-10T10-00-00-0194a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.jsonl");
        let first = parse(&p, None).unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        writeln!(f, r#"{{"timestamp":"2025-01-10T11:00:00.000Z","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":3600,"cached_input_tokens":2100,"output_tokens":760,"reasoning_output_tokens":160,"total_tokens":4360}},"last_token_usage":{{"input_tokens":100,"cached_input_tokens":0,"output_tokens":10,"reasoning_output_tokens":0,"total_tokens":110}}}}}}}}"#).unwrap();
        let second = parse(&p, Some(&first.cursor)).unwrap();
        assert!(!second.full_reparse);
        assert_eq!(second.events.len(), 1);
        assert_eq!(second.events[0].tokens.input, 100);
        assert_eq!(second.events[0].model_raw, "gpt-5-codex");
    }

    #[test]
    fn corrupt_lines_are_counted() {
        let out = parse(&fixture("codex/sessions/2025/01/10/rollout-2025-01-10T10-00-00-0194a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.jsonl"), None).unwrap();
        assert_eq!(out.skipped.malformed, 1);
    }
}
