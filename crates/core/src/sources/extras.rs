//! Smaller CLI agents: Qwen CLI, Droid, Goose, Kimi, Grok Build, Zed Agent, Amp.
//!
// Ported from Tokscale crates/tokscale-core/src/sessions/{qwen,droid,goose,kimi,grok,zed,amp}.rs
// (MIT): file locations, field names and bucket rules. Heuristics that only refine timing or
// attribution (Droid transcript apportioning, Grok subagent model evidence) are simplified;
// see docs/data-sources.md.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    infer_provider, normalize_project, parse_jsonl, parse_whole, percent_decode, short_hash, Source,
};
use crate::env::{Env, Os};
use crate::model::{FileCursor, ParseOutput, SourceId, Tokens, UsageEvent};
use crate::util::{first, json_i64, json_str, json_ts, parse_ts};

fn mtime(path: &Path) -> i64 {
    crate::util::file_meta(path).map(|m| m.1).unwrap_or(0)
}

fn nonneg(v: Option<&Value>) -> i64 {
    json_i64(v).unwrap_or(0).max(0)
}

fn new_event(
    source: &str,
    key: String,
    model: &str,
    ts: i64,
    session: &str,
    tokens: Tokens,
) -> UsageEvent {
    let mut e = UsageEvent::new(source, key, model, ts);
    e.session_id = Some(session.to_string());
    e.tokens = tokens;
    e.provider = infer_provider(model);
    e
}

// ============================================================================ Qwen CLI

pub struct Qwen;

impl Source for Qwen {
    fn id(&self) -> SourceId {
        "qwen"
    }
    fn display_name(&self) -> &'static str {
        "Qwen CLI"
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        vec![env.home.join(".qwen").join("projects")]
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["*/chats/*.jsonl".into()]
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        parse_qwen(path, prev)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct QwenState {
    index: u64,
}

/// Gemini-style `usageMetadata`: prompt is cache-inclusive; thoughts may be inside candidates
/// when `total == prompt + candidates`.
fn qwen_tokens(u: &Value) -> Tokens {
    let prompt = nonneg(u.get("promptTokenCount"));
    let candidates = nonneg(u.get("candidatesTokenCount"));
    let thoughts = nonneg(u.get("thoughtsTokenCount"));
    let cached = nonneg(u.get("cachedContentTokenCount"));
    let input = if cached <= prompt {
        prompt - cached
    } else {
        prompt
    };
    let inside = thoughts > 0
        && match json_i64(u.get("totalTokenCount")) {
            Some(0) => candidates > 0,
            Some(t) => t > 0 && t == prompt + candidates,
            None => false,
        };
    let (output, reasoning) = if inside {
        let r = thoughts.min(candidates);
        (candidates - r, r)
    } else {
        (candidates, thoughts)
    };
    Tokens {
        input,
        output,
        reasoning,
        cache_read: cached,
        ..Default::default()
    }
}

fn parse_qwen(path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
    let fallback_ts = mtime(path);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let project_dir = path
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    parse_jsonl::<QwenState>(path, prev, |st, raw, out| {
        if !raw.windows(13).any(|w| w == b"usageMetadata") {
            return;
        }
        let v: Value = match serde_json::from_slice(raw) {
            Ok(v) => v,
            Err(_) => {
                out.skipped.malformed += 1;
                return;
            }
        };
        if json_str(v.get("type")) != Some("assistant") {
            return;
        }
        let Some(u) = v.get("usageMetadata") else {
            return;
        };
        let tokens = qwen_tokens(u);
        let index = st.index;
        st.index += 1;
        if tokens.is_zero() {
            out.skipped.zero_tokens += 1;
            return;
        }
        let session = json_str(v.get("sessionId"))
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{project_dir}-{stem}"));
        let model = json_str(v.get("model")).unwrap_or("unknown");
        let ts = json_ts(v.get("timestamp")).unwrap_or(fallback_ts);
        let key = match json_str(v.get("uuid")) {
            Some(id) => format!("qwen:{session}:{id}"),
            None => format!("qwen:{session}:{index}"),
        };
        let mut e = new_event("qwen", key, model, ts, &session, tokens);
        e.provider = Some("alibaba".into());
        e.project_path = json_str(v.get("cwd")).and_then(normalize_project);
        out.events.push(e);
    })
}

// ============================================================================ Droid (Factory)

pub struct Droid;

impl Source for Droid {
    fn id(&self) -> SourceId {
        "droid"
    }
    fn display_name(&self) -> &'static str {
        "Droid"
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        vec![env.home.join(".factory").join("sessions")]
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["**/*.settings.json".into()]
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        parse_whole(path, prev, |out| parse_droid(path, out))
    }
}

/// `custom:Claude-Opus-4.5-Thinking-[Anthropic]-0` → `claude-opus-4-5-thinking-0`.
pub fn droid_model_name(raw: &str) -> String {
    let s = raw.strip_prefix("custom:").unwrap_or(raw);
    let mut out = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let lowered = out.trim_end_matches('-').to_lowercase().replace('.', "-");
    let mut collapsed = String::with_capacity(lowered.len());
    for c in lowered.chars() {
        if !(c == '-' && collapsed.ends_with('-')) {
            collapsed.push(c);
        }
    }
    collapsed
}

fn is_routing_label(m: &str) -> bool {
    matches!(m, "auto" | "default" | "router" | "factory-router")
}

/// The JSONL transcript next to the settings file mentions the model in a reminder line.
fn droid_model_from_transcript(settings: &Path) -> Option<String> {
    let name = settings.file_name()?.to_str()?;
    let jsonl = settings.with_file_name(format!("{}.jsonl", name.strip_suffix(".settings.json")?));
    let mut buf = Vec::new();
    std::fs::File::open(jsonl)
        .ok()?
        .take(2 * 1024 * 1024)
        .read_to_end(&mut buf)
        .ok()?;
    let text = String::from_utf8_lossy(&buf);
    for line in text.lines().take(500) {
        if let Some(pos) = line.find("Model:") {
            let m: String = line[pos + 6..]
                .chars()
                .take_while(|&c| c != '[' && c != '\\' && c != '"')
                .collect();
            let m = m.trim();
            if !m.is_empty() {
                return Some(m.to_string());
            }
        }
    }
    None
}

/// Droid keeps only a cumulative per-session total; it is stored as one replaceable event
/// dated at the last write (floored at the provider-lock time).
fn parse_droid(path: &Path, out: &mut ParseOutput) -> Result<()> {
    let v: Value = match serde_json::from_slice(&std::fs::read(path)?) {
        Ok(v) => v,
        Err(_) => {
            out.skipped.malformed += 1;
            return Ok(());
        }
    };
    let Some(u) = v.get("tokenUsage") else {
        out.skipped.no_usage += 1;
        return Ok(());
    };
    let tokens = Tokens {
        input: nonneg(u.get("inputTokens")),
        output: nonneg(u.get("outputTokens")),
        reasoning: nonneg(u.get("thinkingTokens")),
        cache_read: nonneg(u.get("cacheReadTokens")),
        cache_write_5m: nonneg(u.get("cacheCreationTokens")),
        cache_write_1h: 0,
    };
    if tokens.is_zero() {
        out.skipped.zero_tokens += 1;
        return Ok(());
    }
    let session = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".settings.json"))
        .unwrap_or("unknown")
        .to_string();
    let mut model = json_str(v.get("model")).map(droid_model_name);
    if model.as_deref().is_none_or(is_routing_label) {
        let routed = json_str(v.pointer("/effectiveFactoryRouterModel/modelId"))
            .map(droid_model_name)
            .or_else(|| droid_model_from_transcript(path).map(|m| droid_model_name(&m)));
        if routed.is_some() {
            model = routed;
        }
    }
    let model = model.unwrap_or_else(|| "unknown".into());
    let lock = json_str(v.get("providerLockTimestamp"))
        .and_then(parse_ts)
        .filter(|t| *t > 0);
    let modified = Some(mtime(path)).filter(|t| *t > 0);
    let ts = match (modified, lock) {
        (Some(m), Some(l)) => m.max(l),
        (Some(m), None) => m,
        (None, Some(l)) => l,
        (None, None) => chrono::Utc::now().timestamp_millis(),
    };
    let mut e = new_event(
        "droid",
        format!("droid:{session}"),
        &model,
        ts,
        &session,
        tokens,
    );
    e.replace = true;
    e.project_path = json_str(first(&v, &["cwd", "workingDirectory"])).and_then(normalize_project);
    out.events.push(e);
    Ok(())
}

// ============================================================================ Goose

pub struct Goose;

impl Source for Goose {
    fn id(&self) -> SourceId {
        "goose"
    }
    fn display_name(&self) -> &'static str {
        "Goose"
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        let mut v = Vec::new();
        if let Some(root) = env.var("GOOSE_PATH_ROOT").filter(|_| !env.is_wsl) {
            v.push(crate::env::expand_tilde(env, root).join("data/sessions/sessions.db"));
        }
        match env.os {
            Os::Windows => {
                v.push(
                    env.app_config()
                        .join("Block/goose/data/sessions/sessions.db"),
                );
            }
            Os::MacOs => {
                v.push(
                    env.home
                        .join("Library/Application Support/goose/sessions/sessions.db"),
                );
                v.push(
                    env.home
                        .join("Library/Application Support/Block/goose/sessions/sessions.db"),
                );
            }
            Os::Linux => {}
        }
        v.push(env.xdg_data().join("goose/sessions/sessions.db"));
        v.push(
            env.home
                .join(".local/share/Block/goose/sessions/sessions.db"),
        );
        v
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["sessions.db".into()]
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        parse_whole(path, prev, |out| parse_goose(path, out))
    }
}

fn goose_model(cfg: Option<&str>) -> Option<String> {
    let v: Value = serde_json::from_str(cfg?).ok()?;
    json_str(v.get("model_name"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn goose_ts(s: &str) -> i64 {
    parse_ts(s)
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
                .ok()
                .map(|d| d.and_utc().timestamp_millis())
        })
        .unwrap_or(0)
}

fn goose_tokens(input: i64, output: i64, total: i64) -> Tokens {
    Tokens {
        input,
        output,
        reasoning: (total - input - output).max(0),
        ..Default::default()
    }
}

/// Dated rows of `usage_ledger` become events; each session's remaining (undated) usage is one
/// replaceable event at the session start.
fn parse_goose(path: &Path, out: &mut ParseOutput) -> Result<()> {
    let db = crate::sqlite_ro::open(path)?;
    if !crate::sqlite_ro::has_table(&db, "sessions") {
        out.warnings.push("no `sessions` table".into());
        return Ok(());
    }
    let cols = crate::sqlite_ro::columns(&db, "sessions");
    let col = |c: &str| {
        if cols.iter().any(|x| x == c) {
            c.to_string()
        } else {
            "NULL".to_string()
        }
    };
    let mut dated: HashMap<String, (i64, i64, i64)> = HashMap::new();
    let mut all: HashMap<String, (i64, i64, i64)> = HashMap::new();
    if crate::sqlite_ro::has_table(&db, "usage_ledger") {
        let mut stmt = db.prepare(
            "SELECT l.id, l.session_id, l.created_timestamp, l.model, l.input_tokens, l.output_tokens,
                    l.total_tokens, s.model_config_json, l.cost_source, s.working_dir
             FROM usage_ledger l JOIN sessions s ON s.id = l.session_id",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let session: String = r.get(1)?;
            let created: i64 = r.get::<_, Option<i64>>(2)?.unwrap_or(0);
            let (i, o, t) = (
                r.get::<_, Option<i64>>(4)?.unwrap_or(0).max(0),
                r.get::<_, Option<i64>>(5)?.unwrap_or(0).max(0),
                r.get::<_, Option<i64>>(6)?.unwrap_or(0).max(0),
            );
            if i == 0 && o == 0 && t == 0 {
                continue;
            }
            let a = all.entry(session.clone()).or_default();
            *a = (a.0 + i, a.1 + o, a.2 + t);
            let carried = r.get::<_, Option<String>>(8)?.as_deref() == Some("carried_forward");
            if created <= 0 || carried {
                continue;
            }
            let model = r
                .get::<_, Option<String>>(3)?
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty())
                .or_else(|| goose_model(r.get::<_, Option<String>>(7).ok().flatten().as_deref()));
            let Some(model) = model else { continue };
            let d = dated.entry(session.clone()).or_default();
            *d = (d.0 + i, d.1 + o, d.2 + t);
            let ts = crate::util::epoch_to_ms(created as f64).unwrap_or(0);
            let mut e = new_event(
                "goose",
                format!("goose:{session}:{id}"),
                &model,
                ts,
                &session,
                goose_tokens(i, o, t),
            );
            e.project_path = r
                .get::<_, Option<String>>(9)?
                .as_deref()
                .and_then(normalize_project);
            out.events.push(e);
        }
    }
    let sql = format!(
        "SELECT id, model_config_json, created_at, {}, {}, {}, {}, {}, {}, {} FROM sessions",
        col("total_tokens"),
        col("input_tokens"),
        col("output_tokens"),
        col("accumulated_total_tokens"),
        col("accumulated_input_tokens"),
        col("accumulated_output_tokens"),
        col("working_dir"),
    );
    let mut stmt = db.prepare(&sql)?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let session: String = r.get(0)?;
        let Some(model) = goose_model(r.get::<_, Option<String>>(1)?.as_deref()) else {
            out.skipped.no_usage += 1;
            continue;
        };
        let created = r
            .get::<_, Option<String>>(2)?
            .map(|s| goose_ts(&s))
            .unwrap_or(0);
        let g = |i: usize| -> rusqlite::Result<Option<i64>> { r.get::<_, Option<i64>>(i) };
        let mut total = g(6)?.or(g(3)?).unwrap_or(0).max(0);
        let mut input = g(7)?.or(g(4)?).unwrap_or(0).max(0);
        let mut output = g(8)?.or(g(5)?).unwrap_or(0).max(0);
        let (ai, ao, at) = all.get(&session).copied().unwrap_or_default();
        let (di, d_o, dt) = dated.get(&session).copied().unwrap_or_default();
        input = input.max(ai) - di;
        output = output.max(ao) - d_o;
        total = total.max(at) - dt;
        let tokens = goose_tokens(input.max(0), output.max(0), total.max(0));
        if tokens.is_zero() {
            continue;
        }
        let ts = if created > 0 { created } else { mtime(path) };
        let mut e = new_event(
            "goose",
            format!("goose:{session}"),
            &model,
            ts,
            &session,
            tokens,
        );
        e.replace = true;
        e.project_path = r
            .get::<_, Option<String>>(9)?
            .as_deref()
            .and_then(normalize_project);
        out.events.push(e);
    }
    Ok(())
}

// ============================================================================ Kimi

pub struct Kimi;

impl Source for Kimi {
    fn id(&self) -> SourceId {
        "kimi"
    }
    fn display_name(&self) -> &'static str {
        "Kimi CLI"
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        let code_home = env
            .var("KIMI_CODE_HOME")
            .filter(|_| !env.is_wsl)
            .map(|h| crate::env::expand_tilde(env, h))
            .unwrap_or_else(|| env.home.join(".kimi-code"));
        vec![
            env.home.join(".kimi").join("sessions"),
            code_home.join("sessions"),
        ]
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["**/wire.jsonl".into()]
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        if is_kimi_code(path) {
            parse_kimi_code(path, prev)
        } else {
            parse_kimi_legacy(path, prev)
        }
    }
}

/// Kimi Code: `<root>/sessions/<WORKSPACE>/<SESSION>/agents/<AGENT>/wire.jsonl`.
fn is_kimi_code(path: &Path) -> bool {
    path.parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .is_some_and(|n| n == "agents")
}

fn kimi_usage(u: &Value) -> Tokens {
    Tokens {
        input: nonneg(first(u, &["input_other", "inputOther"])),
        output: nonneg(u.get("output")),
        cache_read: nonneg(first(u, &["input_cache_read", "inputCacheRead"])),
        cache_write_5m: nonneg(first(u, &["input_cache_creation", "inputCacheCreation"])),
        ..Default::default()
    }
}

#[derive(Default, Serialize, Deserialize)]
struct KimiState {
    index: u64,
    model: Option<String>,
}

fn parse_kimi_legacy(path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
    let session = path
        .parent()
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    // `~/.kimi/config.json` names the model.
    let model = path
        .ancestors()
        .nth(4)
        .and_then(|root| std::fs::read_to_string(root.join("config.json")).ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| {
            json_str(v.get("model"))
                .filter(|m| !m.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "kimi-for-coding".into());
    let fallback_ts = mtime(path);
    parse_jsonl::<KimiState>(path, prev, |st, raw, out| {
        if !raw.windows(12).any(|w| w == b"StatusUpdate") {
            return;
        }
        let v: Value = match serde_json::from_slice(raw) {
            Ok(v) => v,
            Err(_) => {
                out.skipped.malformed += 1;
                return;
            }
        };
        if json_str(v.pointer("/message/type")) != Some("StatusUpdate") {
            return;
        }
        let Some(u) = v.pointer("/message/payload/token_usage") else {
            return;
        };
        let tokens = kimi_usage(u);
        let index = st.index;
        st.index += 1;
        if tokens.is_zero() {
            out.skipped.zero_tokens += 1;
            return;
        }
        let ts = v
            .get("timestamp")
            .and_then(Value::as_f64)
            .map(|s| (s * 1000.0) as i64)
            .filter(|t| *t > 0)
            .unwrap_or(fallback_ts);
        let key = match json_str(v.pointer("/message/payload/message_id")) {
            Some(id) => format!("kimi:{session}:{id}"),
            None => format!("kimi:{session}:{index}"),
        };
        let mut e = new_event("kimi", key, &model, ts, &session, tokens);
        e.provider = Some("moonshot".into());
        out.events.push(e);
    })
}

fn kimi_code_workspace(path: &Path) -> Option<String> {
    // wire.jsonl → AGENT → agents → SESSION → SLUG → sessions → root
    let slug_dir = path.ancestors().nth(4)?;
    let root = slug_dir.parent()?.parent()?;
    let slug = slug_dir.file_name()?.to_str()?;
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("workspaces.json")).ok()?).ok()?;
    json_str(v.pointer(&format!("/workspaces/{slug}/root"))).and_then(normalize_project)
}

fn concrete_kimi_model(m: &str) -> Option<String> {
    let m = m.trim();
    let m = m.strip_prefix("kimi-code/").unwrap_or(m).trim();
    let symbolic = m.len() >= 4 && m.starts_with("__") && m.ends_with("__");
    (!m.is_empty() && !symbolic).then(|| m.to_string())
}

fn parse_kimi_code(path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
    let session = path
        .ancestors()
        .nth(3)
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let agent = path
        .parent()
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let project = kimi_code_workspace(path);
    let fallback_ts = mtime(path);
    parse_jsonl::<KimiState>(path, prev, |st, raw, out| {
        let v: Value = match serde_json::from_slice(raw) {
            Ok(v) => v,
            Err(_) => {
                out.skipped.malformed += 1;
                return;
            }
        };
        if json_str(v.get("agentId")).is_some_and(|a| a != agent) {
            return;
        }
        match json_str(v.get("type")) {
            Some("llm.request") => {
                if let Some(m) = json_str(v.get("model")).and_then(concrete_kimi_model) {
                    st.model = Some(m);
                }
            }
            // Only turn-scoped records are per-call usage; session-scoped ones are bookkeeping.
            Some("usage.record") if json_str(v.get("usageScope")) == Some("turn") => {
                let index = st.index;
                st.index += 1;
                let Some(u) = v.get("usage") else { return };
                let tokens = kimi_usage(u);
                if tokens.is_zero() {
                    out.skipped.zero_tokens += 1;
                    return;
                }
                let model = json_str(v.get("model"))
                    .and_then(concrete_kimi_model)
                    .or_else(|| st.model.clone())
                    .unwrap_or_else(|| "kimi-for-coding".into());
                let ts = json_i64(v.get("time"))
                    .filter(|t| *t > 0)
                    .unwrap_or(fallback_ts);
                let mut e = new_event(
                    "kimi",
                    format!("kimi:{session}:{agent}:{index}"),
                    &model,
                    ts,
                    &session,
                    tokens,
                );
                e.provider = Some("moonshot".into());
                e.project_path = project.clone();
                e.is_subagent = agent != "main" && !agent.is_empty() && agent != session;
                out.events.push(e);
            }
            _ => {}
        }
    })
}

// ============================================================================ Grok Build

pub struct Grok;

impl Source for Grok {
    fn id(&self) -> SourceId {
        "grok"
    }
    fn display_name(&self) -> &'static str {
        "Grok Build"
    }
    fn is_beta(&self) -> bool {
        true
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        let home = env
            .var("GROK_HOME")
            .filter(|_| !env.is_wsl)
            .map(|h| crate::env::expand_tilde(env, h))
            .unwrap_or_else(|| env.home.join(".grok"));
        vec![home.join("logs").join("unified.jsonl")]
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["unified.jsonl".into()]
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        parse_grok(path, prev)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct GrokState {
    /// pid → model announced by the process.
    pid_model: HashMap<String, String>,
    /// session → model.
    session_model: HashMap<String, String>,
}

/// `~/.grok/sessions/<urlencoded-workspace>/<session-id>/` maps sessions to workspaces.
fn grok_workspaces(unified: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(root) = unified.parent().and_then(Path::parent) else {
        return map;
    };
    let Ok(ws) = std::fs::read_dir(root.join("sessions")) else {
        return map;
    };
    for w in ws.flatten() {
        let Some(project) = normalize_project(&percent_decode(&w.file_name().to_string_lossy()))
        else {
            continue;
        };
        if let Ok(ss) = std::fs::read_dir(w.path()) {
            for s in ss.flatten() {
                map.insert(s.file_name().to_string_lossy().to_string(), project.clone());
            }
        }
    }
    map
}

fn parse_grok(path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
    let fallback_ts = mtime(path);
    let workspaces = grok_workspaces(path);
    parse_jsonl::<GrokState>(path, prev, |st, raw, out| {
        let v: Value = match serde_json::from_slice(raw) {
            Ok(v) => v,
            Err(_) => {
                out.skipped.malformed += 1;
                return;
            }
        };
        let msg = json_str(v.get("msg")).unwrap_or("");
        let pid = json_i64(v.get("pid")).map(|p| p.to_string());
        let sid = json_str(v.get("sid"))
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);
        let ctx = v.get("ctx");
        let announced = match msg {
            "model changed" => json_str(ctx.and_then(|c| c.get("model"))),
            "model catalog: notifying clients" => {
                json_str(ctx.and_then(|c| c.get("current_model_id")))
            }
            "backend_search: model switch" => {
                ctx.and_then(|c| json_str(first(c, &["new_model", "model", "current_model_id"])))
            }
            "subagent model resolved" => {
                ctx.and_then(|c| json_str(first(c, &["model_id", "model"])))
            }
            _ => None,
        }
        .map(str::trim)
        .filter(|m| !m.is_empty() && *m != "grok-unknown");
        if let Some(m) = announced {
            match (&sid, &pid) {
                (Some(s), _) => {
                    st.session_model.insert(s.clone(), m.to_string());
                }
                (None, Some(p)) => {
                    st.pid_model.insert(p.clone(), m.to_string());
                }
                _ => {}
            }
            return;
        }
        if msg != "shell.turn.inference_done" {
            return;
        }
        let (Some(session), Some(c)) = (sid, ctx) else {
            return;
        };
        let prompt = nonneg(c.get("prompt_tokens"));
        let completion = nonneg(c.get("completion_tokens"));
        let cached = nonneg(c.get("cached_prompt_tokens")).min(prompt);
        let reasoning = nonneg(c.get("reasoning_tokens")).min(completion);
        let tokens = Tokens {
            input: prompt - cached,
            output: completion - reasoning,
            reasoning,
            cache_read: cached,
            ..Default::default()
        };
        if tokens.is_zero() {
            out.skipped.zero_tokens += 1;
            return;
        }
        let model = st
            .session_model
            .get(&session)
            .or_else(|| pid.as_ref().and_then(|p| st.pid_model.get(p)))
            .cloned()
            .unwrap_or_else(|| "grok-unknown".into());
        let ts = json_ts(v.get("ts")).unwrap_or(fallback_ts);
        let id = [
            v.get("event_id"),
            v.get("eventId"),
            v.get("id"),
            c.get("event_id"),
            c.get("request_id"),
            c.get("id"),
        ]
        .into_iter()
        .find_map(json_str)
        .map(str::to_string)
        .unwrap_or_else(|| short_hash(&[&String::from_utf8_lossy(raw)]));
        let mut e = new_event(
            "grok",
            format!("grok:{session}:{id}"),
            &model,
            ts,
            &session,
            tokens,
        );
        e.provider = Some("xai".into());
        e.project_path = workspaces.get(&session).cloned();
        e.is_subagent = c.get("subagent_id").is_some();
        out.events.push(e);
    })
}

// ============================================================================ Zed Agent

pub struct Zed;

impl Source for Zed {
    fn id(&self) -> SourceId {
        "zed"
    }
    fn display_name(&self) -> &'static str {
        "Zed Agent"
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        let base = match env.os {
            Os::MacOs => env.home.join("Library/Application Support/Zed"),
            Os::Windows => env.app_local_data().join("Zed"),
            Os::Linux => env.xdg_data().join("zed"),
        };
        vec![base.join("threads").join("threads.db")]
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["threads.db".into()]
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        parse_whole(path, prev, |out| parse_zed(path, out))
    }
}

fn zed_usage(v: &Value) -> Tokens {
    let f = |k: &str| -> i64 {
        v.get(k)
            .and_then(|x| {
                x.as_i64()
                    .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0)
            .max(0)
    };
    Tokens {
        input: f("input_tokens"),
        output: f("output_tokens"),
        cache_read: f("cache_read_input_tokens"),
        cache_write_5m: f("cache_creation_input_tokens"),
        ..Default::default()
    }
}

fn decode_zed(data_type: &str, data: &[u8]) -> Option<Vec<u8>> {
    const MAX: u64 = 32 * 1024 * 1024;
    match data_type.trim().to_ascii_lowercase().as_str() {
        "json" => (data.len() as u64 <= MAX).then(|| data.to_vec()),
        "zstd" => {
            let mut out = Vec::new();
            zstd::Decoder::new(data)
                .ok()?
                .take(MAX + 1)
                .read_to_end(&mut out)
                .ok()?;
            (out.len() as u64 <= MAX).then_some(out)
        }
        _ => None,
    }
}

/// One replaceable event per thread. Only Zed-hosted models and ChatGPT-subscription threads
/// are counted (external agents have their own sources), as upstream does.
fn parse_zed(path: &Path, out: &mut ParseOutput) -> Result<()> {
    let db = crate::sqlite_ro::open(path)?;
    if !crate::sqlite_ro::has_table(&db, "threads") {
        out.warnings.push("no `threads` table".into());
        return Ok(());
    }
    let cols = crate::sqlite_ro::columns(&db, "threads");
    let col = |c: &str| {
        if cols.iter().any(|x| x == c) {
            c.to_string()
        } else {
            "NULL".to_string()
        }
    };
    let sql = format!(
        "SELECT id, updated_at, {}, {}, data_type, data FROM threads",
        col("created_at"),
        col("folder_paths")
    );
    let mut stmt = db.prepare(&sql)?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        let updated: Option<String> = r.get(1)?;
        let created: Option<String> = r.get(2)?;
        let folders: Option<String> = r.get(3)?;
        let data_type: String = r.get::<_, Option<String>>(4)?.unwrap_or_default();
        let data: Vec<u8> = r.get::<_, Option<Vec<u8>>>(5)?.unwrap_or_default();
        let Some(thread) =
            decode_zed(&data_type, &data).and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        else {
            out.skipped.malformed += 1;
            continue;
        };
        if thread.get("imported").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let provider =
            json_str(thread.pointer("/model/provider")).map(|p| p.trim().to_ascii_lowercase());
        let subscribed = match provider.as_deref() {
            Some("zed.dev") => false,
            Some("openai-subscribed") => true,
            _ => {
                out.skipped.other += 1;
                continue;
            }
        };
        let Some(model) = json_str(thread.pointer("/model/model"))
            .map(str::trim)
            .filter(|m| !m.is_empty())
        else {
            out.skipped.no_usage += 1;
            continue;
        };
        let mut per_request = Tokens::default();
        match thread.get("request_token_usage") {
            Some(Value::Object(m)) => m.values().for_each(|u| per_request.add(&zed_usage(u))),
            Some(Value::Array(a)) => a.iter().for_each(|u| per_request.add(&zed_usage(u))),
            _ => {}
        }
        let cumulative = thread
            .get("cumulative_token_usage")
            .map(zed_usage)
            .filter(|t| !t.is_zero());
        let tokens = match (subscribed, cumulative) {
            (true, Some(c)) => c,
            _ if !per_request.is_zero() => per_request,
            (_, Some(c)) => c,
            _ => {
                out.skipped.zero_tokens += 1;
                continue;
            }
        };
        let ts = created
            .as_deref()
            .and_then(parse_ts)
            .or_else(|| updated.as_deref().and_then(parse_ts))
            .or_else(|| json_ts(thread.get("updated_at")))
            .unwrap_or_else(|| mtime(path));
        let mut e = new_event("zed", format!("zed:{id}"), model, ts, &id, tokens);
        e.replace = true;
        e.provider = provider;
        e.project_path = folders
            .as_deref()
            .and_then(|f| f.lines().find(|l| !l.trim().is_empty()).map(str::to_string))
            .and_then(|f| normalize_project(&f));
        out.events.push(e);
    }
    Ok(())
}

// ============================================================================ Amp (legacy local threads)

pub struct Amp;

impl Source for Amp {
    fn id(&self) -> SourceId {
        "amp"
    }
    fn display_name(&self) -> &'static str {
        "Amp"
    }
    fn is_beta(&self) -> bool {
        true
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        vec![env.xdg_data().join("amp").join("threads")]
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["*.json".into()]
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        parse_whole(path, prev, |out| parse_amp(path, out))
    }
}

fn amp_tokens(u: &Value) -> Tokens {
    Tokens {
        input: nonneg(first(u, &["inputTokens", "input"])),
        output: nonneg(first(u, &["outputTokens", "output"])),
        cache_read: nonneg(u.get("cacheReadInputTokens")),
        cache_write_5m: nonneg(u.get("cacheCreationInputTokens")),
        ..Default::default()
    }
}

/// Per-message usage of assistant messages; the usage ledger is used only when no message
/// carries usage. Amp credits are USD and become the reported cost.
fn parse_amp(path: &Path, out: &mut ParseOutput) -> Result<()> {
    let v: Value = match serde_json::from_slice(&std::fs::read(path)?) {
        Ok(v) => v,
        Err(_) => {
            out.skipped.malformed += 1;
            return Ok(());
        }
    };
    let thread = json_str(v.get("id"))
        .map(str::to_string)
        .unwrap_or_else(|| {
            path.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        });
    let created = json_i64(v.get("created"))
        .filter(|t| *t > 0)
        .unwrap_or_else(|| mtime(path));
    let mut found = false;
    for m in v
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if json_str(m.get("role")) != Some("assistant") {
            continue;
        }
        let Some(u) = m.get("usage") else { continue };
        let Some(model) = json_str(u.get("model")) else {
            continue;
        };
        let id = json_i64(m.get("messageId")).unwrap_or(0).max(0);
        let ts = json_ts(u.get("timestamp")).unwrap_or(created + id * 1000);
        let mut e = new_event(
            "amp",
            format!("amp:{thread}:{id}"),
            model,
            ts,
            &thread,
            amp_tokens(u),
        );
        e.cost_reported = u
            .get("credits")
            .and_then(Value::as_f64)
            .filter(|c| *c > 0.0);
        if e.tokens.is_zero() {
            out.skipped.zero_tokens += 1;
            continue;
        }
        out.events.push(e);
        found = true;
    }
    if !found {
        for (i, ev) in v
            .pointer("/usageLedger/events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            let Some(model) = json_str(ev.get("model")) else {
                continue;
            };
            let tokens = ev.get("tokens").map(amp_tokens).unwrap_or_default();
            let ts = json_ts(ev.get("timestamp")).unwrap_or(created);
            let mut e = new_event(
                "amp",
                format!("amp:{thread}:ledger:{i}"),
                model,
                ts,
                &thread,
                tokens,
            );
            e.cost_reported = ev
                .get("credits")
                .and_then(Value::as_f64)
                .filter(|c| *c > 0.0);
            if e.tokens.is_zero() && e.cost_reported.is_none() {
                continue;
            }
            out.events.push(e);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::test_util::fixture;

    #[test]
    fn qwen_buckets() {
        let out = Qwen
            .parse_file(&fixture("qwen/projects/-home-demo-q/chats/s1.jsonl"), None)
            .unwrap();
        assert_eq!(out.events.len(), 2, "{:?}", out.events);
        // prompt 1000 incl. 400 cached; thoughts inside candidates (total == prompt+candidates).
        assert_eq!(
            out.events[0].tokens,
            Tokens {
                input: 600,
                output: 150,
                reasoning: 50,
                cache_read: 400,
                ..Default::default()
            }
        );
        assert_eq!(out.events[0].project_path.as_deref(), Some("/home/demo/q"));
        // thoughts separate when total includes them.
        assert_eq!(out.events[1].tokens.output, 100);
        assert_eq!(out.events[1].tokens.reasoning, 30);
    }

    #[test]
    fn droid_session_total() {
        let out = Droid
            .parse_file(
                &fixture("droid/sessions/proj/0b5c1a52-0000-4000-8000-000000000001.settings.json"),
                None,
            )
            .unwrap();
        assert_eq!(out.events.len(), 1);
        let e = &out.events[0];
        assert!(e.replace);
        assert_eq!(e.model_raw, "claude-opus-4-5-thinking");
        assert_eq!(
            e.tokens,
            Tokens {
                input: 1200,
                output: 300,
                reasoning: 40,
                cache_read: 9000,
                cache_write_5m: 800,
                cache_write_1h: 0
            }
        );
        assert_eq!(
            droid_model_name("custom:Claude-Opus-4.5-Thinking-[Anthropic]-0"),
            "claude-opus-4-5-thinking-0"
        );
    }

    #[test]
    fn goose_ledger_and_residual() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sessions.db");
        let c = rusqlite::Connection::open(&p).unwrap();
        c.execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, model_config_json TEXT, created_at TEXT, working_dir TEXT,
                total_tokens INTEGER, input_tokens INTEGER, output_tokens INTEGER,
                accumulated_total_tokens INTEGER, accumulated_input_tokens INTEGER, accumulated_output_tokens INTEGER);
             CREATE TABLE usage_ledger (id INTEGER PRIMARY KEY, session_id TEXT, created_timestamp INTEGER, model TEXT,
                input_tokens INTEGER, output_tokens INTEGER, total_tokens INTEGER, cost_source TEXT);
             INSERT INTO sessions VALUES ('s1', '{\"model_name\":\"gpt-4.1\"}', '2025-01-10 10:00:00', '/home/demo/g',
                0, 0, 0, 1700, 1500, 200);
             INSERT INTO usage_ledger VALUES (1, 's1', 1736503300, 'gpt-4.1', 1000, 100, 1100, 'provider');",
        )
        .unwrap();
        drop(c);
        let out = Goose.parse_file(&p, None).unwrap();
        assert_eq!(out.events.len(), 2, "{:?}", out.events);
        let ledger = out
            .events
            .iter()
            .find(|e| e.dedup_key == "goose:s1:1")
            .unwrap();
        assert_eq!(ledger.tokens.input, 1000);
        assert_eq!(ledger.ts, 1_736_503_300_000);
        let rest = out
            .events
            .iter()
            .find(|e| e.dedup_key == "goose:s1")
            .unwrap();
        assert_eq!(
            (rest.tokens.input, rest.tokens.output, rest.tokens.reasoning),
            (500, 100, 0)
        );
        assert_eq!(rest.project_path.as_deref(), Some("/home/demo/g"));
        // The database file was not modified.
        assert!(!dir.path().join("sessions.db-journal").exists());
    }

    #[test]
    fn kimi_legacy_and_code() {
        let out = Kimi
            .parse_file(&fixture("kimi/.kimi/sessions/g1/sess-k1/wire.jsonl"), None)
            .unwrap();
        assert_eq!(out.events.len(), 2, "{:?}", out.events);
        assert_eq!(out.events[0].model_raw, "kimi-k2-turbo");
        assert_eq!(
            out.events[0].tokens,
            Tokens {
                input: 100,
                output: 20,
                cache_read: 900,
                cache_write_5m: 10,
                ..Default::default()
            }
        );
        let code = Kimi
            .parse_file(
                &fixture("kimi/.kimi-code/sessions/ws1/sess-k2/agents/main/wire.jsonl"),
                None,
            )
            .unwrap();
        // One turn record (the session-scoped one is ignored); model from llm.request.
        assert_eq!(code.events.len(), 1, "{:?}", code.events);
        assert_eq!(code.events[0].model_raw, "kimi-k2.5");
        assert_eq!(
            code.events[0].project_path.as_deref(),
            Some("/home/demo/kimi")
        );
    }

    #[test]
    fn grok_unified_log() {
        let out = Grok
            .parse_file(&fixture("grok/.grok/logs/unified.jsonl"), None)
            .unwrap();
        // Three inference rows, one exact duplicate.
        assert_eq!(out.events.len(), 3, "{:?}", out.events);
        let a = &out.events[0];
        assert_eq!(a.model_raw, "grok-composer-2.5-fast");
        assert_eq!(
            a.tokens,
            Tokens {
                input: 40,
                output: 20,
                reasoning: 5,
                cache_read: 60,
                ..Default::default()
            }
        );
        assert_eq!(a.project_path.as_deref(), Some("/home/demo/grok app"));
        assert_eq!(out.skipped.duplicate, 1);
    }

    #[test]
    fn zed_threads() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("threads.db");
        let c = rusqlite::Connection::open(&p).unwrap();
        c.execute_batch(
            "CREATE TABLE threads (id TEXT PRIMARY KEY, summary TEXT, updated_at TEXT, created_at TEXT,
                folder_paths TEXT, data_type TEXT, data BLOB);",
        )
        .unwrap();
        let hosted = br#"{"model":{"provider":"zed.dev","model":"claude-sonnet-4-5"},
            "request_token_usage":{"a":{"input_tokens":100,"output_tokens":10,"cache_read_input_tokens":1000},
                                   "b":{"input_tokens":50,"output_tokens":5}}}"#;
        let own_key = br#"{"model":{"provider":"anthropic","model":"claude-sonnet-4-5"},
            "request_token_usage":{"a":{"input_tokens":1,"output_tokens":1}}}"#;
        let z = zstd::encode_all(&hosted[..], 3).unwrap();
        c.execute(
            "INSERT INTO threads VALUES ('t1','x','2025-01-10T10:05:00Z','2025-01-10T10:00:00Z','/home/demo/zed','zstd',?1)",
            [z],
        )
        .unwrap();
        c.execute(
            "INSERT INTO threads VALUES ('t2','x','2025-01-10T10:05:00Z','2025-01-10T10:00:00Z',NULL,'json',?1)",
            [own_key.to_vec()],
        )
        .unwrap();
        drop(c);
        let out = Zed.parse_file(&p, None).unwrap();
        assert_eq!(out.events.len(), 1, "{:?}", out.events);
        let e = &out.events[0];
        assert_eq!(
            e.tokens,
            Tokens {
                input: 150,
                output: 15,
                cache_read: 1000,
                ..Default::default()
            }
        );
        assert_eq!(e.project_path.as_deref(), Some("/home/demo/zed"));
        assert_eq!(e.ts, 1_736_503_200_000);
    }

    #[test]
    fn amp_thread() {
        let out = Amp
            .parse_file(&fixture("amp/threads/T-abc.json"), None)
            .unwrap();
        assert_eq!(out.events.len(), 2, "{:?}", out.events);
        assert_eq!(out.events[0].cost_reported, Some(0.75));
        assert_eq!(out.events[0].tokens.cache_read, 2000);
    }
}
