//! Cline, Roo Code and Kilo Code task logs in VS Code-family `globalStorage`, plus Cline CLI
//! sessions.
//!
// Ported from Tokscale crates/tokscale-core/src/sessions/{roocode,cline}.rs (MIT): the
// `api_req_started` payload, the Roo/Kilo gross-input boundary and Cline CLI metrics.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::Value;

use super::{infer_provider, normalize_project, parse_whole, Source};
use crate::env::Env;
use crate::model::{FileCursor, ParseOutput, SourceId, Tokens, UsageEvent};
use crate::util::{json_f64, json_i64, json_str, json_ts};

/// Roo Code v3.29.5 (2025-11-02) started writing `tokensIn` gross of cache reads and writes.
const GROSS_INPUT_FROM_MS: i64 = 1_762_041_600_000;

pub struct VsCodeTasks {
    id: SourceId,
    name: &'static str,
    extension_ids: &'static [&'static str],
}

impl VsCodeTasks {
    pub const fn cline() -> Self {
        Self {
            id: "cline",
            name: "Cline",
            extension_ids: &["saoudrizwan.claude-dev"],
        }
    }
    pub const fn roo() -> Self {
        Self {
            id: "roo_code",
            name: "Roo Code",
            extension_ids: &["rooveterinaryinc.roo-cline"],
        }
    }
    pub const fn kilo() -> Self {
        Self {
            id: "kilo_code",
            name: "Kilo Code",
            extension_ids: &["kilocode.kilo-code"],
        }
    }
}

impl Source for VsCodeTasks {
    fn id(&self) -> SourceId {
        self.id
    }
    fn display_name(&self) -> &'static str {
        self.name
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for gs in env.vscode_global_storage_dirs() {
            for ext in self.extension_ids {
                out.push(gs.join(ext).join("tasks"));
            }
        }
        out
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["*/ui_messages.json".into()]
    }
    fn max_depth(&self) -> usize {
        2
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        let id = self.id;
        parse_whole(path, prev, |out| parse_ui_messages(id, path, out))
    }
}

/// Whether `tokensIn` already includes the cache buckets.
fn gross_input(source: &str, ts: i64, api_protocol: Option<&str>) -> bool {
    if source == "cline" {
        return false;
    }
    if ts >= GROSS_INPUT_FROM_MS {
        return true;
    }
    api_protocol
        .map(str::trim)
        .and_then(|p| p.rsplit('/').next())
        .is_some_and(|p| p.eq_ignore_ascii_case("openai"))
}

/// Model (and workspace) from the sibling `api_conversation_history.json`, whose
/// `<environment_details>` blocks name the current model. Only these two values are kept.
fn task_context(ui_messages: &Path) -> (Option<String>, Option<String>) {
    let dir = ui_messages.parent().unwrap_or(Path::new("."));
    let mut model = None;
    let mut workspace = None;
    if let Ok(content) = std::fs::read_to_string(dir.join("api_conversation_history.json")) {
        const START: &str = "<environment_details>";
        const END: &str = "</environment_details>";
        let mut offset = 0;
        while let Some(rel) = content[offset..].find(START) {
            let start = offset + rel + START.len();
            let Some(end_rel) = content[start..].find(END) else {
                break;
            };
            let block = &content[start..start + end_rel];
            if let Some(m) = tag(block, "model") {
                model = Some(m);
            }
            if workspace.is_none() {
                workspace = workspace_dir(block);
            }
            offset = start + end_rel + END.len();
        }
    }
    if model.is_none() {
        // Cline: task_metadata.json → model_usage[].model_id (last one wins).
        model = std::fs::read_to_string(dir.join("task_metadata.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| {
                v.get("model_usage")?
                    .as_array()?
                    .iter()
                    .rev()
                    .find_map(|u| json_str(u.get("model_id")).map(str::to_string))
            });
    }
    (model, workspace)
}

fn tag(block: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let s = block.find(&open)? + open.len();
    let e = block[s..].find(&close)?;
    let v = block[s..s + e].trim();
    (!v.is_empty()).then(|| v.to_string())
}

/// `# Current Workspace Directory (/path/to/repo) Files` (JSON-escaped inside the history file).
fn workspace_dir(block: &str) -> Option<String> {
    const MARK: &str = "Current Workspace Directory (";
    let s = block.find(MARK)? + MARK.len();
    let e = block[s..].find(')')?;
    let raw = block[s..s + e].replace("\\\\", "\\");
    normalize_project(&raw)
}

fn parse_ui_messages(source: &str, path: &Path, out: &mut ParseOutput) -> Result<()> {
    let entries: Vec<Value> = match serde_json::from_slice(&std::fs::read(path)?) {
        Ok(v) => v,
        Err(_) => {
            out.skipped.malformed += 1;
            return Ok(());
        }
    };
    let task = path
        .parent()
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "unknown".into());
    let (task_model, workspace) = task_context(path);
    for e in &entries {
        if json_str(e.get("type")) != Some("say")
            || json_str(e.get("say")) != Some("api_req_started")
        {
            continue;
        }
        let Some(text) = json_str(e.get("text")) else {
            continue;
        };
        let Some(ts) = json_ts(e.get("ts")) else {
            out.skipped.malformed += 1;
            continue;
        };
        let Ok(p) = serde_json::from_str::<Value>(text) else {
            out.skipped.malformed += 1;
            continue;
        };
        let n = |k: &str| json_i64(p.get(k)).unwrap_or(0).max(0);
        let (tin, tout, cr, cw) = (
            n("tokensIn"),
            n("tokensOut"),
            n("cacheReads"),
            n("cacheWrites"),
        );
        let protocol = json_str(p.get("apiProtocol"));
        let input = if gross_input(source, ts, protocol) {
            (tin - cr - cw).max(0)
        } else {
            tin
        };
        let cost = json_f64(p.get("cost")).filter(|c| c.is_finite() && *c >= 0.0);
        let tokens = Tokens {
            input,
            output: tout,
            cache_read: cr,
            cache_write_5m: cw,
            ..Default::default()
        };
        if tokens.is_zero() && cost.is_none() {
            // A request still in flight: no numbers yet.
            out.skipped.zero_tokens += 1;
            continue;
        }
        let model = e
            .pointer("/modelInfo/modelId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_string)
            .or_else(|| task_model.clone())
            .unwrap_or_else(|| "unknown".into());
        let mut ev = UsageEvent::new(source, format!("{source}:{task}:{ts}"), &model, ts);
        ev.session_id = Some(task.clone());
        ev.tokens = tokens;
        ev.cost_reported = cost;
        ev.project_path = workspace.clone();
        ev.provider = e
            .pointer("/modelInfo/providerId")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| infer_provider(&model));
        out.events.push(ev);
    }
    Ok(())
}

// ============================================================================ Cline CLI

pub struct ClineCli;

impl Source for ClineCli {
    fn id(&self) -> SourceId {
        "cline_cli"
    }
    fn display_name(&self) -> &'static str {
        "Cline CLI"
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        if !env.is_wsl {
            if let Some(d) = env.var("CLINE_SESSION_DATA_DIR") {
                return vec![crate::env::expand_tilde(env, d)];
            }
            if let Some(d) = env.var("CLINE_DATA_DIR") {
                return vec![crate::env::expand_tilde(env, d).join("sessions")];
            }
            if let Some(d) = env.var("CLINE_DIR") {
                return vec![crate::env::expand_tilde(env, d)
                    .join("data")
                    .join("sessions")];
            }
        }
        vec![env.home.join(".cline").join("data").join("sessions")]
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["**/*.messages.json".into()]
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        parse_whole(path, prev, |out| parse_cline_cli(path, out))
    }
}

/// `<session>.messages.json` with a `<session>.json` manifest next to it. SDK metrics are gross of
/// cache.
fn parse_cline_cli(path: &Path, out: &mut ParseOutput) -> Result<()> {
    let file: Value = match serde_json::from_slice(&std::fs::read(path)?) {
        Ok(v) => v,
        Err(_) => {
            out.skipped.malformed += 1;
            return Ok(());
        }
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let stem = name.strip_suffix(".messages.json").unwrap_or(name);
    let manifest: Value = std::fs::read(path.with_file_name(format!("{stem}.json")))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    let session = json_str(file.get("sessionId"))
        .or_else(|| json_str(manifest.get("session_id")))
        .unwrap_or(stem)
        .to_string();
    let project = json_str(manifest.get("workspace_root"))
        .or_else(|| json_str(manifest.get("cwd")))
        .and_then(normalize_project);
    let mut model = json_str(manifest.get("model"))
        .filter(|m| !m.trim().is_empty())
        .map(str::to_string);
    let mut provider = json_str(manifest.get("provider")).map(str::to_string);
    let fallback_ts = crate::util::file_meta(path).map(|m| m.1).unwrap_or(0);
    let mut index = 0usize;
    for m in file
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if json_str(m.get("role")) != Some("assistant") {
            continue;
        }
        if let Some(id) = json_str(m.pointer("/modelInfo/id")).filter(|s| !s.trim().is_empty()) {
            model = Some(id.to_string());
        }
        if let Some(p) = json_str(m.pointer("/modelInfo/provider")).filter(|s| !s.trim().is_empty())
        {
            provider = Some(p.to_string());
        }
        let Some(metrics) = m.get("metrics") else {
            continue;
        };
        let n = |k: &str| json_i64(metrics.get(k)).unwrap_or(0).max(0);
        let (cr, cw) = (n("cacheReadTokens"), n("cacheWriteTokens"));
        let tokens = Tokens {
            input: (n("inputTokens") - cr - cw).max(0),
            output: n("outputTokens"),
            cache_read: cr,
            cache_write_5m: cw,
            ..Default::default()
        };
        let cost = json_f64(metrics.get("cost")).filter(|c| c.is_finite() && *c >= 0.0);
        if tokens.is_zero() && cost.is_none() {
            continue;
        }
        let model_name = model.clone().unwrap_or_else(|| "unknown".into());
        let key = match json_str(m.get("id")).filter(|s| !s.trim().is_empty()) {
            Some(id) => format!("cline-cli:{session}:{id}"),
            None => format!("cline-cli:{session}:{index}"),
        };
        index += 1;
        let ts = json_ts(m.get("ts")).unwrap_or(fallback_ts);
        let mut ev = UsageEvent::new("cline_cli", key, &model_name, ts);
        ev.session_id = Some(session.clone());
        ev.tokens = tokens;
        ev.cost_reported = cost;
        ev.project_path = project.clone();
        ev.provider = provider.clone().or_else(|| infer_provider(&model_name));
        out.events.push(ev);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::test_util::fixture;

    #[test]
    fn cline_is_never_gross() {
        let out = VsCodeTasks::cline()
            .parse_file(
                &fixture("vscode/saoudrizwan.claude-dev/tasks/1736499600000/ui_messages.json"),
                None,
            )
            .unwrap();
        assert_eq!(out.events.len(), 2, "{:?}", out.events);
        let e = &out.events[0];
        assert_eq!(
            e.tokens,
            Tokens {
                input: 10,
                output: 200,
                cache_read: 5000,
                cache_write_5m: 300,
                ..Default::default()
            }
        );
        assert_eq!(e.cost_reported, Some(0.0321));
        assert_eq!(e.model_raw, "claude-sonnet-4-5");
        assert_eq!(e.project_path.as_deref(), Some("/home/demo/cline-app"));
        // In-flight request with no numbers yet is skipped.
        assert_eq!(out.skipped.zero_tokens, 1);
    }

    #[test]
    fn roo_gross_input_boundary() {
        let out = VsCodeTasks::roo()
            .parse_file(
                &fixture("vscode/rooveterinaryinc.roo-cline/tasks/task-r1/ui_messages.json"),
                None,
            )
            .unwrap();
        assert_eq!(out.events.len(), 3, "{:?}", out.events);
        // Before 2025-11-02 and anthropic protocol: disjoint.
        assert_eq!(out.events[0].tokens.input, 1000);
        // Before the boundary but openai protocol: gross → residual.
        assert_eq!(out.events[1].tokens.input, 1000 - 600 - 100);
        // After the boundary: gross regardless of protocol.
        assert_eq!(out.events[2].tokens.input, 2000 - 1500);
        assert_eq!(out.events[2].model_raw, "anthropic/claude-sonnet-4.5");
    }

    #[test]
    fn cline_cli_messages() {
        let out = ClineCli
            .parse_file(&fixture("cline_cli/sessions/s-1/s-1.messages.json"), None)
            .unwrap();
        assert_eq!(out.events.len(), 1);
        let e = &out.events[0];
        assert_eq!(
            e.tokens,
            Tokens {
                input: 100,
                output: 50,
                cache_read: 800,
                cache_write_5m: 100,
                ..Default::default()
            }
        );
        assert_eq!(e.model_raw, "claude-sonnet-4-5");
        assert_eq!(e.project_path.as_deref(), Some("/home/demo/cli"));
    }
}
