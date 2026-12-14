//! Gemini CLI chat recordings (`~/.gemini/tmp/<project>/chats/*.json[l]`) and headless
//! stream-json output.
//!
// Ported from Tokscale crates/tokscale-core/src/sessions/gemini.rs (MIT): token key aliases,
// cache-inclusive input detection and headless `stats` handling.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{parse_jsonl, parse_whole, short_hash, Source};
use crate::env::Env;
use crate::model::{FileCursor, ParseOutput, SourceId, Tokens, UsageEvent};
use crate::util::{first, json_str, json_ts};

pub const ID: SourceId = "gemini";
const PARSER_VERSION: u32 = 1;

pub struct Gemini;

/// `$GEMINI_CLI_HOME` (used as the `.gemini` folder itself) or `~/.gemini`.
pub fn gemini_home(env: &Env) -> PathBuf {
    match env.var("GEMINI_CLI_HOME").filter(|_| !env.is_wsl) {
        Some(h) => crate::env::expand_tilde(env, h),
        None => env.home.join(".gemini"),
    }
}

impl Source for Gemini {
    fn id(&self) -> SourceId {
        ID
    }
    fn display_name(&self) -> &'static str {
        "Gemini CLI"
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        vec![gemini_home(env).join("tmp")]
    }
    fn watch_globs(&self) -> Vec<String> {
        vec![
            "*/chats/*.json".into(),
            "*/chats/*.jsonl".into(),
            "**/session-*.json".into(),
            "**/session-*.jsonl".into(),
        ]
    }
    fn parser_version(&self) -> u32 {
        PARSER_VERSION
    }
    fn subscription_billed(&self) -> bool {
        true
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        if path.extension().is_some_and(|e| e == "jsonl") {
            parse_jsonl_file(path, prev)
        } else {
            parse_json_file(path, prev)
        }
    }
}

/// Token counts as written by Gemini CLI (several historical key spellings).
#[derive(Debug, Default, Clone, Copy)]
struct GeminiTokens {
    input: i64,
    output: i64,
    cached: i64,
    thoughts: i64,
    tool: i64,
    total: Option<i64>,
}

fn i64_of(v: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter().find_map(|k| v.get(*k).and_then(Value::as_i64))
}

fn read_tokens(v: &Value) -> GeminiTokens {
    GeminiTokens {
        input: i64_of(
            v,
            &[
                "input",
                "prompt",
                "input_tokens",
                "prompt_tokens",
                "promptTokenCount",
            ],
        )
        .unwrap_or(0),
        output: i64_of(
            v,
            &[
                "output",
                "candidates",
                "output_tokens",
                "completion_tokens",
                "candidatesTokenCount",
            ],
        )
        .unwrap_or(0),
        cached: i64_of(v, &["cached", "cached_tokens", "cachedContentTokenCount"]).unwrap_or(0),
        thoughts: i64_of(
            v,
            &[
                "thoughts",
                "reasoning",
                "thoughts_tokens",
                "thoughtsTokenCount",
            ],
        )
        .unwrap_or(0),
        tool: i64_of(v, &["tool", "tool_tokens", "toolUsePromptTokenCount"]).unwrap_or(0),
        total: i64_of(v, &["total", "totalTokenCount", "total_tokens"]),
    }
}

/// Recording messages: `input` is usually net of cache, but some versions write a
/// cache-inclusive input. Detected from `total`.
fn session_tokens(t: GeminiTokens) -> Tokens {
    let input = t.input.max(0);
    let cached = t.cached.max(0);
    let (output, thoughts, tool) = (t.output.max(0), t.thoughts.max(0), t.tool.max(0));
    let inclusive = input + output + thoughts + tool;
    let net_input = match t.total {
        Some(total)
            if cached > 0 && total.max(0) == inclusive && total.max(0) != inclusive + cached =>
        {
            input - cached.min(input)
        }
        _ => input,
    };
    Tokens {
        input: net_input + tool,
        output,
        reasoning: thoughts,
        cache_read: cached,
        ..Default::default()
    }
}

fn event(
    session: &str,
    key: String,
    model: &str,
    ts: i64,
    tokens: Tokens,
    project: Option<&str>,
) -> UsageEvent {
    let mut e = UsageEvent::new(ID, key, model, ts);
    e.session_id = Some(session.to_string());
    e.tokens = tokens;
    e.provider = Some("google".into());
    e.project_path = project.map(str::to_string);
    e
}

/// Best-effort project path: newer Gemini CLI versions write `.project_root` in the project's
/// temp folder. Older ones only keep a hash of the path.
fn project_for(path: &Path) -> Option<String> {
    let dir = path.parent()?;
    let dir = if dir.file_name().is_some_and(|n| n == "chats") {
        dir.parent()?
    } else {
        dir
    };
    let raw = std::fs::read_to_string(dir.join(".project_root")).ok()?;
    super::normalize_project(raw.trim())
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn mtime(path: &Path) -> i64 {
    crate::util::file_meta(path).map(|m| m.1).unwrap_or(0)
}

#[derive(Default, Serialize, Deserialize)]
struct JsonlState {
    session: Option<String>,
    model: Option<String>,
    project: Option<String>,
}

/// Chat recordings (>= 0.39) and headless `--output-format stream-json`.
fn parse_jsonl_file(path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
    let fallback_ts = mtime(path);
    let file_session = stem(path);
    let project = project_for(path);
    parse_jsonl::<JsonlState>(path, prev, |st, raw, out| {
        let v: Value = match serde_json::from_slice(raw) {
            Ok(v) => v,
            Err(_) => {
                out.skipped.malformed += 1;
                return;
            }
        };
        if v.get("$set").is_some() {
            return;
        }
        if st.project.is_none() {
            st.project = project.clone();
        }
        if let Some(s) = json_str(first(&v, &["sessionId", "session_id"])) {
            st.session = Some(s.to_string());
        }
        let ty = json_str(v.get("type")).unwrap_or("");
        if ty == "init" {
            if let Some(m) = json_str(v.get("model")) {
                st.model = Some(m.to_string());
            }
            return;
        }
        let session = st.session.clone().unwrap_or_else(|| file_session.clone());
        if ty == "gemini" || v.get("tokens").is_some() {
            if let Some(m) = json_str(v.get("model")) {
                st.model = Some(m.to_string());
            }
            let Some(tv) = v.get("tokens") else {
                out.skipped.no_usage += 1;
                return;
            };
            let Some(model) = st.model.clone() else {
                out.skipped.no_usage += 1;
                return;
            };
            let tokens = session_tokens(read_tokens(tv));
            if tokens.is_zero() {
                out.skipped.zero_tokens += 1;
                return;
            }
            let ts = json_ts(first(&v, &["timestamp", "created_at"])).unwrap_or(fallback_ts);
            let key = match json_str(v.get("id")) {
                Some(id) => format!("gemini:{session}:{id}"),
                None => format!(
                    "gemini:{session}:{ts}:{}",
                    short_hash(&[&model, &format!("{tokens:?}")])
                ),
            };
            out.events.push(event(
                &session,
                key,
                &model,
                ts,
                tokens,
                st.project.as_deref(),
            ));
            return;
        }
        if let Some(stats) = v.get("stats").or_else(|| v.pointer("/result/stats")) {
            let ts = json_ts(first(&v, &["timestamp", "created_at"])).unwrap_or(fallback_ts);
            push_stats(
                out,
                stats,
                st.model.clone(),
                &session,
                ts,
                st.project.as_deref(),
            );
        }
    })
}

/// Aggregated `stats` of a headless run (per-model totals; prompt counts are cache-inclusive).
fn push_stats(
    out: &mut ParseOutput,
    stats: &Value,
    hint: Option<String>,
    session: &str,
    ts: i64,
    project: Option<&str>,
) {
    let mut pairs: Vec<(String, &Value)> = Vec::new();
    if let Some(models) = stats.get("models").and_then(Value::as_object) {
        for (m, data) in models {
            pairs.push((m.clone(), data));
        }
    }
    if pairs.is_empty() {
        pairs.push((hint.unwrap_or_else(|| "unknown".into()), stats));
    }
    for (model, data) in pairs {
        let tv = data.get("tokens").unwrap_or(data);
        let prompt = i64_of(tv, &["prompt", "input_tokens", "prompt_tokens"]);
        let net = i64_of(tv, &["input"]);
        let input = prompt.or(net).unwrap_or(0).max(0);
        let output = i64_of(
            tv,
            &["candidates", "output", "output_tokens", "candidates_tokens"],
        )
        .unwrap_or(0)
        .max(0);
        let cached = i64_of(tv, &["cached", "cached_tokens"]).unwrap_or(0).max(0);
        let reasoning = i64_of(
            tv,
            &[
                "thoughts",
                "thoughts_tokens",
                "reasoning",
                "reasoning_tokens",
            ],
        )
        .unwrap_or(0)
        .max(0);
        // `input` alone (without a tokens wrapper) is already net of cache.
        let includes_cache = prompt.is_some() || data.get("tokens").is_some() || net.is_none();
        let tokens = Tokens {
            input: if includes_cache {
                input - cached.min(input)
            } else {
                input
            },
            output,
            reasoning,
            cache_read: cached,
            ..Default::default()
        };
        if tokens.is_zero() {
            continue;
        }
        let key = format!("gemini:{session}:stats:{model}:{ts}");
        out.events
            .push(event(session, key, &model, ts, tokens, project));
    }
}

/// Chat recordings (<= 0.38, one JSON document rewritten as the chat grows) and legacy
/// `session-*.json` files.
fn parse_json_file(path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
    parse_whole(path, prev, |out| {
        let bytes = std::fs::read(path)?;
        let v: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(_) => {
                out.skipped.malformed += 1;
                return Ok(());
            }
        };
        let fallback_ts = mtime(path);
        let project = project_for(path);
        let session = json_str(first(&v, &["sessionId", "session_id"]))
            .map(str::to_string)
            .unwrap_or_else(|| stem(path));
        if let Some(messages) = v.get("messages").and_then(Value::as_array) {
            for m in messages {
                let Some(tv) = m.get("tokens") else { continue };
                let Some(model) = json_str(m.get("model")) else {
                    out.skipped.no_usage += 1;
                    continue;
                };
                let tokens = session_tokens(read_tokens(tv));
                if tokens.is_zero() {
                    out.skipped.zero_tokens += 1;
                    continue;
                }
                let ts = json_ts(m.get("timestamp")).unwrap_or(fallback_ts);
                let key = match json_str(m.get("id")) {
                    Some(id) => format!("gemini:{session}:{id}"),
                    None => format!(
                        "gemini:{session}:{ts}:{}",
                        short_hash(&[model, &format!("{tokens:?}")])
                    ),
                };
                out.events
                    .push(event(&session, key, model, ts, tokens, project.as_deref()));
            }
        } else if let Some(stats) = v.get("stats").or_else(|| v.pointer("/result/stats")) {
            let ts = json_ts(first(&v, &["timestamp", "created_at"])).unwrap_or(fallback_ts);
            let hint = json_str(v.get("model")).map(str::to_string);
            push_stats(out, stats, hint, &session, ts, project.as_deref());
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::test_util::{fixture, temp_copy};
    use std::io::Write;

    #[test]
    fn json_recording_buckets() {
        let out = Gemini
            .parse_file(
                &fixture("gemini/tmp/abc123/chats/session-2025-01-10.json"),
                None,
            )
            .unwrap();
        assert_eq!(out.events.len(), 2, "{:?}", out.events);
        let a = &out.events[0];
        assert_eq!(a.dedup_key, "gemini:gs-1:m2");
        // thoughts → reasoning, tool → input, cached separate.
        assert_eq!(
            a.tokens,
            Tokens {
                input: 1000 + 20,
                output: 200,
                reasoning: 50,
                cache_read: 300,
                ..Default::default()
            }
        );
        assert_eq!(a.project_path.as_deref(), Some("/home/demo/gem"));
        // Cache-inclusive input (total == input+output+thoughts+tool): cached subtracted.
        let b = &out.events[1];
        assert_eq!(b.tokens.input, 600);
        assert_eq!(b.tokens.cache_read, 400);
        // Unchanged file: nothing re-emitted.
        let again = Gemini
            .parse_file(
                &fixture("gemini/tmp/abc123/chats/session-2025-01-10.json"),
                Some(&out.cursor),
            )
            .unwrap();
        assert!(again.events.is_empty());
    }

    #[test]
    fn jsonl_recording_dedups_rewritten_messages_and_resumes() {
        let (_d, p) = temp_copy("gemini/tmp/abc123/chats/session-2025-01-11.jsonl");
        let out = Gemini.parse_file(&p, None).unwrap();
        // m1 is appended twice while streaming; the larger copy wins.
        assert_eq!(out.events.len(), 2, "{:?}", out.events);
        let m1 = out
            .events
            .iter()
            .find(|e| e.dedup_key == "gemini:gs-2:m1")
            .unwrap();
        assert_eq!(m1.tokens.output, 80);
        assert_eq!(m1.model_raw, "gemini-2.5-pro");
        assert_eq!(out.skipped.malformed, 1);
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        writeln!(f, r#"{{"id":"m9","type":"gemini","timestamp":"2025-01-11T10:09:00Z","model":"gemini-2.5-flash","tokens":{{"input":10,"output":5,"cached":0,"thoughts":0,"tool":0,"total":15}}}}"#).unwrap();
        let next = Gemini.parse_file(&p, Some(&out.cursor)).unwrap();
        assert!(!next.full_reparse);
        assert_eq!(next.events.len(), 1);
        assert_eq!(next.events[0].session_id.as_deref(), Some("gs-2"));
    }

    #[test]
    fn headless_stats() {
        let out = Gemini
            .parse_file(&fixture("gemini/tmp/headless/session-headless.jsonl"), None)
            .unwrap();
        assert_eq!(out.events.len(), 1, "{:?}", out.events);
        let e = &out.events[0];
        assert_eq!(e.model_raw, "gemini-2.5-flash");
        assert_eq!(e.session_id.as_deref(), Some("hl-1"));
        assert_eq!(
            e.tokens,
            Tokens {
                input: 700,
                output: 90,
                reasoning: 30,
                cache_read: 300,
                ..Default::default()
            }
        );
    }
}
