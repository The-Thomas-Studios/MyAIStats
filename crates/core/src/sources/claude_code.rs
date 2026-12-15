//! Claude Code transcripts (`<config>/projects/**/*.jsonl`).
//!
//! Format details and dedup rules ported from Tokscale
//! `crates/tokscale-core/src/sessions/claudecode.rs` and ccusage
//! `rust/adapters/claude/src/{dedupe,paths,load}.rs` (MIT). See `docs/data-sources.md`.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Deserialize;

use super::Source;
use crate::agents;
use crate::env::Env;
use crate::merge::dedup_in_place;
use crate::model::{
    ApiError, FileCursor, LimitSnapshot, ParseOutput, SourceId, Timing, Tokens, ToolCall,
    ToolResult, UsageEvent,
};
use crate::util;
use serde_json::value::RawValue;

pub const ID: SourceId = "claude_code";
const PARSER_VERSION: u32 = 4;
const LIMIT_MARKER: &[u8] = b"Claude AI usage limit reached";

pub struct ClaudeCode;

/// Claude config directories, in the order ccusage resolves them.
///
/// Ported from ccusage `rust/crates/ccusage-cli/src/home.rs` (MIT).
pub fn config_dirs(env: &Env) -> Vec<PathBuf> {
    if !env.is_wsl {
        if let Some(raw) = env.var("CLAUDE_CONFIG_DIR") {
            let mut out = Vec::new();
            for part in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                let p = crate::env::expand_tilde(env, part);
                // A path that ends in `projects` means its parent config dir.
                let p = if p.file_name().is_some_and(|n| n == "projects") {
                    p.parent().map(Path::to_path_buf).unwrap_or(p)
                } else {
                    p
                };
                if !out.contains(&p) {
                    out.push(p);
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
    }
    vec![env.xdg_config().join("claude"), env.home.join(".claude")]
}

impl Source for ClaudeCode {
    fn id(&self) -> SourceId {
        ID
    }
    fn display_name(&self) -> &'static str {
        "Claude Code"
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        config_dirs(env)
            .into_iter()
            .map(|d| d.join("projects"))
            .collect()
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["**/*.jsonl".into()]
    }
    fn accept_file(&self, path: &Path) -> bool {
        let s = path.to_string_lossy().replace('\\', "/");
        // Workflow journals under subagents/ are not usage transcripts.
        !(s.contains("/subagents/") && s.ends_with("/journal.jsonl"))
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

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    ty: Option<String>,
    timestamp: Option<String>,
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
    #[serde(rename = "requestId")]
    request_id: Option<String>,
    cwd: Option<String>,
    #[serde(rename = "isSidechain", default)]
    is_sidechain: bool,
    #[serde(rename = "isApiErrorMessage")]
    is_api_error: Option<bool>,
    subtype: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    usage: Option<Usage>,
    /// Kept raw: only tool-call names, ids, file paths and sizes are read from it.
    content: Option<Box<RawValue>>,
}

/// A content block: `tool_use` (assistant) or `tool_result` (user). Text blocks are ignored.
#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    ty: Option<String>,
    id: Option<String>,
    name: Option<String>,
    input: Option<Box<RawValue>>,
    tool_use_id: Option<String>,
    content: Option<Box<RawValue>>,
    is_error: Option<bool>,
}

fn blocks(content: Option<&RawValue>) -> Vec<Block> {
    match content {
        Some(c) if c.get().starts_with('[') => serde_json::from_str(c.get()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

#[derive(Deserialize, Default, Clone)]
struct Usage {
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cache_creation_input_tokens: Option<i64>,
    cache_read_input_tokens: Option<i64>,
    cache_creation: Option<CacheCreation>,
    speed: Option<String>,
    iterations: Option<Vec<serde_json::Value>>,
}

#[derive(Deserialize, Default, Clone)]
struct CacheCreation {
    ephemeral_5m_input_tokens: Option<i64>,
    ephemeral_1h_input_tokens: Option<i64>,
}

impl Usage {
    fn reports_cache_split(&self) -> bool {
        self.cache_read_input_tokens.is_some() || self.cache_creation_input_tokens.is_some()
    }

    fn tokens(&self) -> Tokens {
        let cw_total = self.cache_creation_input_tokens.unwrap_or(0).max(0).max(
            self.cache_creation.as_ref().map_or(0, |c| {
                c.ephemeral_5m_input_tokens.unwrap_or(0).max(0)
                    + c.ephemeral_1h_input_tokens.unwrap_or(0).max(0)
            }),
        );
        let cw_1h = self
            .cache_creation
            .as_ref()
            .and_then(|c| c.ephemeral_1h_input_tokens)
            .unwrap_or(0)
            .max(0)
            .min(cw_total);
        Tokens {
            input: self.input_tokens.unwrap_or(0).max(0),
            output: self.output_tokens.unwrap_or(0).max(0),
            reasoning: 0,
            cache_read: self.cache_read_input_tokens.unwrap_or(0).max(0),
            cache_write_5m: cw_total - cw_1h,
            cache_write_1h: cw_1h,
        }
    }

    /// ccusage ranks copies by speed, then by the presence of the cache-creation split.
    fn quality(&self) -> i64 {
        let speed = match self.speed.as_deref() {
            Some("fast") => 2,
            Some(_) => 1,
            None => 0,
        };
        speed * 4
            + i64::from(self.cache_creation.is_some()) * 2
            + i64::from(self.reports_cache_split())
    }
}

#[derive(serde::Serialize, Deserialize, Default)]
struct State {
    session: Option<String>,
    cwd: Option<String>,
    /// When the latest user line (prompt or tool results) was written: the request after it
    /// starts then.
    #[serde(default)]
    last_input: Option<i64>,
}

fn event_key(msg_id: Option<&str>, request_id: Option<&str>, session: &str, ts: i64) -> String {
    match (msg_id, request_id) {
        (Some(m), Some(r)) => format!("cc:{m}:{r}"),
        (Some(m), None) => format!("cc:message:{m}:{session}"),
        _ => format!("cc:ts:{session}:{ts}"),
    }
}

fn is_synthetic(model: &str) -> bool {
    let m = model.trim();
    m.is_empty() || m.starts_with('<')
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    memchr::memmem::find(hay, needle).is_some()
}

/// `Claude AI usage limit reached|<unix_seconds>` → reset time in ms.
///
/// Ported from ccusage `rust/adapters/claude/src/load.rs` (MIT).
pub fn limit_reset_from_line(line: &[u8]) -> Option<i64> {
    let start = memchr::memmem::find(line, LIMIT_MARKER)?;
    let pipe = memchr::memchr(b'|', &line[start..])? + start + 1;
    let end = line[pipe..]
        .iter()
        .position(|b| !b.is_ascii_digit())
        .map_or(line.len(), |o| pipe + o);
    if end == pipe {
        return None;
    }
    let secs: i64 = std::str::from_utf8(&line[pipe..end]).ok()?.parse().ok()?;
    (secs > 0).then_some(secs * 1000)
}

fn parse(path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
    let resume = util::resume_offset(path, prev);
    let mut state: State = match (resume, prev) {
        (Some(_), Some(p)) => serde_json::from_value(p.state.clone()).unwrap_or_default(),
        _ => State::default(),
    };
    let path_str = path.to_string_lossy().replace('\\', "/");
    let file_is_subagent = path_str.contains("/subagents/");
    let fallback_session = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();

    let mut out = ParseOutput {
        full_reparse: resume.is_none(),
        ..Default::default()
    };
    let mut events = Vec::new();
    let mut timings: std::collections::HashMap<String, (i64, i64)> = Default::default();

    let consumed = util::read_lines_from(path, resume.unwrap_or(0), |raw| {
        // Cheap prefilter: assistant lines, user lines (tool results, request start), API
        // errors and limit notices matter.
        let maybe_limit = contains(raw, LIMIT_MARKER);
        let user = contains(raw, b"\"type\":\"user\"");
        if !contains(raw, b"\"assistant\"") && !maybe_limit && !user && !contains(raw, b"api_error")
        {
            return;
        }
        let line: Line = match serde_json::from_slice(raw) {
            Ok(l) => l,
            Err(_) => {
                out.skipped.malformed += 1;
                return;
            }
        };
        if let Some(s) = &line.session_id {
            state.session.get_or_insert_with(|| s.clone());
        }
        if let Some(c) = line.cwd.as_deref().filter(|c| !c.trim().is_empty()) {
            state.cwd = Some(c.to_string());
        }
        let ts = line.timestamp.as_deref().and_then(util::parse_ts);
        let line_session = || {
            line.session_id
                .clone()
                .or_else(|| state.session.clone())
                .unwrap_or_else(|| fallback_session.clone())
        };

        match line.ty.as_deref() {
            Some("user") => {
                if ts.is_some() {
                    state.last_input = ts;
                }
                // Sizes of tool results; their content is never kept.
                let content = line.message.as_ref().and_then(|m| m.content.as_deref());
                for b in blocks(content) {
                    if b.ty.as_deref() != Some("tool_result") {
                        continue;
                    }
                    let Some(id) = b.tool_use_id else { continue };
                    out.activity.results.push(ToolResult {
                        source: ID.into(),
                        call_id: id,
                        tokens: agents::tokens_of_len(b.content.map_or(0, |c| c.get().len())),
                        is_error: b.is_error == Some(true),
                    });
                }
                return;
            }
            Some("system") if line.subtype.as_deref() == Some("api_error") => {
                if let Some(ts) = ts {
                    out.activity.errors.push(ApiError {
                        source: ID.into(),
                        session_id: Some(line_session()),
                        ts,
                        kind: agents::error_kind(raw).into(),
                    });
                }
                return;
            }
            _ => {}
        }
        if line.is_api_error == Some(true) {
            if let Some(ts) = ts {
                out.activity.errors.push(ApiError {
                    source: ID.into(),
                    session_id: Some(line_session()),
                    ts,
                    kind: agents::error_kind(raw).into(),
                });
            }
        }

        if maybe_limit && line.is_api_error == Some(true) {
            if let Some(reset) = limit_reset_from_line(raw) {
                out.limits.push(LimitSnapshot {
                    tool: ID.into(),
                    window: "5h".into(),
                    used_percent: Some(100.0),
                    window_minutes: Some(300),
                    resets_at: Some(reset),
                    observed_at: ts.unwrap_or(reset - 1),
                    is_estimate: false,
                    origin: "claude_transcript".into(),
                    plan: None,
                });
            }
        }
        if line.ty.as_deref() != Some("assistant") {
            return;
        }
        let Some(msg) = line.message else {
            out.skipped.no_usage += 1;
            return;
        };
        if let Some(ts) = ts.filter(|_| msg.model.as_deref().is_some_and(|m| !is_synthetic(m))) {
            let session = line_session();
            let key = event_key(
                msg.id.as_deref(),
                line.request_id.as_deref(),
                line.session_id.as_deref().unwrap_or(&fallback_session),
                ts,
            );
            for b in blocks(msg.content.as_deref()) {
                if b.ty.as_deref() != Some("tool_use") {
                    continue;
                }
                let (Some(id), Some(name)) = (b.id, b.name) else {
                    continue;
                };
                let kind = agents::action_kind(&name);
                let raw_input = b.input.as_ref().map_or("", |i| i.get());
                let input: serde_json::Value =
                    serde_json::from_str(raw_input).unwrap_or(serde_json::Value::Null);
                out.activity.calls.push(ToolCall {
                    source: ID.into(),
                    call_id: id,
                    session_id: Some(session.clone()),
                    event_key: Some(key.clone()),
                    ts,
                    file_path: agents::target_path(kind, &input),
                    input_hash: Some(agents::input_hash(&name, raw_input.as_bytes())),
                    kind: kind.into(),
                    name,
                });
            }
            if let Some(start) = state.last_input.filter(|s| *s <= ts) {
                let t = timings.entry(key).or_insert((ts - start, ts - start));
                t.0 = t.0.min(ts - start);
                t.1 = t.1.max(ts - start);
            }
        }
        let Some(model) = msg.model.filter(|m| !is_synthetic(m)) else {
            out.skipped.no_usage += 1;
            return;
        };
        let Some(usage) = msg.usage else {
            out.skipped.no_usage += 1;
            return;
        };
        let Some(ts) = ts else {
            out.skipped.other += 1;
            return;
        };
        let key = event_key(
            msg.id.as_deref(),
            line.request_id.as_deref(),
            line.session_id.as_deref().unwrap_or(&fallback_session),
            ts,
        );
        let session = line
            .session_id
            .clone()
            .or_else(|| state.session.clone())
            .unwrap_or_else(|| fallback_session.clone());
        let project = line
            .cwd
            .as_deref()
            .or(state.cwd.as_deref())
            .and_then(super::normalize_project);
        let is_subagent = file_is_subagent || line.is_sidechain;

        let mut ev = UsageEvent::new(ID, key.clone(), model.clone(), ts);
        ev.tokens = usage.tokens();
        ev.quality = usage.quality();
        ev.is_fast = usage.speed.as_deref() == Some("fast");
        ev.session_id = Some(session.clone());
        ev.project_path = project.clone();
        ev.provider = Some("anthropic".into());
        ev.is_subagent = is_subagent;

        // Advisor calls are separate model calls billed on their own model.
        if let Some(iters) = &usage.iterations {
            for (i, it) in iters.iter().enumerate() {
                if it.get("type").and_then(|v| v.as_str()) != Some("advisor_message") {
                    continue;
                }
                let Some(am) = it
                    .get("model")
                    .and_then(|v| v.as_str())
                    .filter(|m| !is_synthetic(m))
                else {
                    continue;
                };
                let Ok(au) = serde_json::from_value::<Usage>(it.clone()) else {
                    continue;
                };
                let mut adv = UsageEvent::new(ID, format!("{key}:advisor:{i}"), am, ts);
                adv.tokens = au.tokens();
                adv.quality = au.quality();
                adv.session_id = Some(session.clone());
                adv.project_path = project.clone();
                adv.provider = Some("anthropic".into());
                adv.is_subagent = is_subagent;
                if !adv.tokens.is_zero() {
                    events.push(adv);
                }
            }
        }
        if ev.tokens.is_zero() {
            out.skipped.zero_tokens += 1;
            return;
        }
        events.push(ev);
    })?;

    let (events, dups) = dedup_in_place(events);
    out.skipped.duplicate += dups;
    out.events = events;
    out.activity.timings = timings
        .into_iter()
        .map(|(event_key, (first_ms, last_ms))| Timing {
            event_key,
            first_ms,
            last_ms,
        })
        .collect();
    out.activity
        .timings
        .sort_by(|a, b| a.event_key.cmp(&b.event_key));
    out.cursor = util::text_cursor(path, consumed, serde_json::to_value(&state)?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::test_util::{fixture, temp_copy};
    use std::io::Write;

    #[test]
    fn tool_calls_results_errors_and_timings() {
        let out = parse(&fixture("claude_code/tools/session-tools.jsonl"), None).unwrap();
        let a = &out.activity;
        let names: Vec<(&str, &str)> = a
            .calls
            .iter()
            .map(|c| (c.name.as_str(), c.kind.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("Read", "read"),
                ("Read", "read"),
                ("Read", "read"),
                ("Bash", "command"),
                ("mcp__demo__ping", "mcp")
            ]
        );
        let first = &a.calls[0];
        assert_eq!(first.call_id, "toolu_1");
        assert_eq!(first.event_key.as_deref(), Some("cc:msg_t1:req_t1"));
        assert_eq!(
            first.file_path.as_deref(),
            Some("/home/demo/app/src/main.rs")
        );
        assert_eq!(first.session_id.as_deref(), Some("sess-t"));
        // The same input hashes the same; a command keeps no path and no text.
        assert_eq!(a.calls[1].input_hash, first.input_hash);
        assert_ne!(a.calls[3].input_hash, first.input_hash);
        assert_eq!(a.calls[3].file_path, None);
        // Result sizes: 398 characters plus quotes ≈ 100 tokens; the error flag is kept.
        assert_eq!(a.results.len(), 3);
        assert_eq!(a.results[0].tokens, 100);
        assert!(a.results[2].is_error);
        assert_eq!(a.errors.len(), 1);
        assert_eq!(a.errors[0].kind, "overloaded");
        // msg_t1: first part 3 s after the prompt, last part 5 s after it.
        let t = a
            .timings
            .iter()
            .find(|t| t.event_key == "cc:msg_t1:req_t1")
            .unwrap();
        assert_eq!((t.first_ms, t.last_ms), (3000, 5000));
        let t4 = a
            .timings
            .iter()
            .find(|t| t.event_key == "cc:msg_t4:req_t4")
            .unwrap();
        assert_eq!((t4.first_ms, t4.last_ms), (14_000, 15_000));
        // Nothing of the text is anywhere in the output.
        assert!(!format!("{a:?}").contains("REDACTED"));
        assert_eq!(out.events.len(), 4);
    }

    #[test]
    fn the_usage_limit_notice_is_an_error_too() {
        let out = parse(
            &fixture("claude_code/projects/-home-demo-app/session-a.jsonl"),
            None,
        )
        .unwrap();
        let kinds: Vec<&str> = out
            .activity
            .errors
            .iter()
            .map(|e| e.kind.as_str())
            .collect();
        assert_eq!(kinds, ["limit"]);
    }

    #[test]
    fn parses_and_dedups_streaming_copies() {
        let out = parse(
            &fixture("claude_code/projects/-home-demo-app/session-a.jsonl"),
            None,
        )
        .unwrap();
        // 3 distinct responses (the first one is written three times while streaming)
        // plus one advisor sub-call billed inside msg_03.
        assert_eq!(out.events.len(), 4, "{:?}", out.events);
        assert_eq!(
            out.events
                .iter()
                .filter(|e| e.dedup_key.contains(":advisor:"))
                .count(),
            1
        );
        let first = &out.events[0];
        assert_eq!(first.dedup_key, "cc:msg_01:req_01");
        assert_eq!(first.model_raw, "claude-sonnet-4-5-20250929");
        assert_eq!(
            first.tokens,
            Tokens {
                input: 12,
                output: 340,
                reasoning: 0,
                cache_read: 15000,
                cache_write_5m: 1500,
                cache_write_1h: 500,
            }
        );
        assert_eq!(first.project_path.as_deref(), Some("/home/demo/app"));
        assert_eq!(first.session_id.as_deref(), Some("sess-a"));
        // Two streaming copies of msg_01 and the standard copy of msg_02.
        assert_eq!(out.skipped.duplicate, 3);
        // The fast copy wins over the standard copy of the same response.
        let fast = &out.events[1];
        assert!(fast.is_fast);
        assert_eq!(fast.tokens.output, 90);
        // Advisor call becomes its own event.
        assert!(out
            .events
            .iter()
            .any(|e| e.dedup_key.ends_with(":advisor:1") && e.model_raw == "claude-opus-4-5"));
        // <synthetic> and corrupt lines are skipped, not fatal.
        assert!(out.skipped.malformed >= 1);
        // Usage-limit notice becomes a real limit snapshot.
        assert_eq!(out.limits.len(), 1);
        assert_eq!(out.limits[0].resets_at, Some(1_736_503_200_000));
    }

    #[test]
    fn incremental_append_reads_only_new_lines() {
        let (_d, p) = temp_copy("claude_code/projects/-home-demo-app/session-a.jsonl");
        let first = parse(&p, None).unwrap();
        assert!(first.full_reparse);
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        writeln!(f, r#"{{"type":"assistant","timestamp":"2025-01-10T12:00:00.000Z","sessionId":"sess-a","requestId":"req_09","cwd":"/home/demo/app","message":{{"id":"msg_09","model":"claude-haiku-4-5","usage":{{"input_tokens":7,"output_tokens":3}}}}}}"#).unwrap();
        let second = parse(&p, Some(&first.cursor)).unwrap();
        assert!(!second.full_reparse);
        assert_eq!(second.events.len(), 1);
        assert_eq!(second.events[0].dedup_key, "cc:msg_09:req_09");
        assert_eq!(second.events[0].tokens.input, 7);
        // Nothing new → nothing emitted.
        let third = parse(&p, Some(&second.cursor)).unwrap();
        assert!(third.events.is_empty());
    }

    #[test]
    fn subagent_counts_toward_parent_session() {
        let out = parse(
            &fixture("claude_code/projects/-home-demo-app/sess-a/subagents/agent-x1.jsonl"),
            None,
        )
        .unwrap();
        assert_eq!(out.events.len(), 1);
        assert!(out.events[0].is_subagent);
        assert_eq!(out.events[0].session_id.as_deref(), Some("sess-a"));
    }

    #[test]
    fn resumed_session_copy_has_same_key() {
        let a = parse(
            &fixture("claude_code/projects/-home-demo-app/session-a.jsonl"),
            None,
        )
        .unwrap();
        let b = parse(
            &fixture("claude_code/projects/-home-demo-app/session-b-resumed.jsonl"),
            None,
        )
        .unwrap();
        let keys_a: std::collections::HashSet<_> =
            a.events.iter().map(|e| e.dedup_key.clone()).collect();
        let shared = b
            .events
            .iter()
            .filter(|e| keys_a.contains(&e.dedup_key))
            .count();
        assert_eq!(shared, 1);
    }

    #[test]
    fn config_dir_resolution() {
        let mut env = Env::with_home("/h", crate::env::Os::Linux);
        assert_eq!(
            config_dirs(&env),
            vec![
                PathBuf::from("/h/.config/claude"),
                PathBuf::from("/h/.claude")
            ]
        );
        env.vars
            .insert("CLAUDE_CONFIG_DIR".into(), "/a, /b/projects".into());
        assert_eq!(
            config_dirs(&env),
            vec![PathBuf::from("/a"), PathBuf::from("/b")]
        );
        assert!(!ClaudeCode.accept_file(Path::new("/x/projects/p/s/subagents/w/journal.jsonl")));
        assert!(ClaudeCode.accept_file(Path::new("/x/projects/p/s/subagents/agent-1.jsonl")));
    }
}
