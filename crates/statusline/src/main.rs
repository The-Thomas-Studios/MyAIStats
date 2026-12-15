//! `myaistats-statusline`: status-line helper for Claude Code and Antigravity CLI.
//!
//! Reads the JSON the tool passes on stdin, appends rate-limit / quota snapshots to
//! `<data>/snapshots/<tool>.jsonl` when they changed, prints a short warning when the session
//! is expensive or its context is bloated, then runs the previously configured status-line
//! command with the same stdin and prints its output (or a short default line).
//!
//! It must stay fast (< 50 ms of its own work) and never fail loudly: every error is swallowed
//! and the exit code is always 0.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

const IDENTIFIER: &str = "app.myaistats.desktop";
const ROTATE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Claude,
    Antigravity,
}

impl Tool {
    fn arg(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Antigravity => "antigravity",
        }
    }
    /// Advice for a bloated context: only commands the tool really has.
    fn advice(self) -> &'static str {
        match self {
            Tool::Claude => "/compact",
            Tool::Antigravity => "new session",
        }
    }
}

struct Args {
    tool: Tool,
    data: PathBuf,
}

fn parse_args() -> Args {
    let mut tool = Tool::Claude;
    let mut data = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--tool" => {
                if it.next().as_deref() == Some("antigravity") {
                    tool = Tool::Antigravity;
                }
            }
            "--data" => data = it.next().map(PathBuf::from),
            _ => {}
        }
    }
    let data = data.unwrap_or_else(|| {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(IDENTIFIER)
    });
    Args { tool, data }
}

struct Config {
    previous: Option<String>,
    warn_cost_usd: f64,
    context_warn_pct: f64,
    warnings: bool,
}

fn load_config(data: &Path, tool: Tool) -> Config {
    let v: Value = fs::read_to_string(data.join("statusline").join(format!("{}.json", tool.arg())))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    Config {
        previous: v
            .get("previous")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty() && !s.contains("myaistats-statusline"))
            .map(str::to_string),
        warn_cost_usd: v.get("warnCostUsd").and_then(Value::as_f64).unwrap_or(5.0),
        context_warn_pct: v
            .get("contextWarnPct")
            .and_then(Value::as_f64)
            .unwrap_or(60.0),
        warnings: v.get("warnings").and_then(Value::as_bool).unwrap_or(true),
    }
}

fn num(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|x| x.is_finite())
}

/// Share of the context window the current prompt fills, in percent.
fn context_pct(input: &Value) -> Option<f64> {
    let cw = input.get("context_window")?;
    let size = num(cw.get("context_window_size"))
        .or_else(|| num(cw.get("size")))
        .or_else(|| num(cw.get("max_tokens")))
        .filter(|s| *s > 0.0)?;
    let u = cw.get("current_usage")?;
    let used: f64 = [
        "input_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
    ]
    .iter()
    .filter_map(|k| num(u.get(*k)))
    .sum();
    Some(used / size * 100.0)
}

fn session_cost(tool: Tool, input: &Value) -> Option<f64> {
    let c = input.get("cost")?;
    match tool {
        Tool::Claude => num(c.get("total_cost_usd")),
        Tool::Antigravity => num(c.get("total_usd")),
    }
}

fn session_id(input: &Value) -> Option<&str> {
    input.get("session_id").and_then(Value::as_str)
}

/// The part of the input worth recording (no prompt text, no paths).
fn record(tool: Tool, input: &Value) -> Option<Map<String, Value>> {
    let mut m = Map::new();
    if let Some(s) = session_id(input) {
        m.insert("session_id".into(), s.into());
    }
    match tool {
        Tool::Claude => {
            let rl = input.get("rate_limits").filter(|v| v.is_object())?;
            m.insert("rate_limits".into(), rl.clone());
            if let Some(id) = input.pointer("/model/id").and_then(Value::as_str) {
                m.insert("model".into(), id.into());
            }
        }
        Tool::Antigravity => {
            let q = input.get("quota").filter(|v| v.is_object())?;
            m.insert("quota".into(), q.clone());
            if let Some(p) = input.get("plan_tier") {
                m.insert("plan_tier".into(), p.clone());
            }
        }
    }
    if let Some(c) = session_cost(tool, input) {
        m.insert("cost".into(), json!(c));
    }
    Some(m)
}

/// Append the record when it differs from the last one written.
fn write_snapshot(data: &Path, tool: Tool, rec: Map<String, Value>) {
    let dir = data.join("snapshots");
    let last_path = dir.join(format!("{}.last", tool.arg()));
    let body = Value::Object(rec.clone()).to_string();
    if fs::read_to_string(&last_path).ok().as_deref() == Some(body.as_str()) {
        return;
    }
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let log = dir.join(format!("{}.jsonl", tool.arg()));
    if fs::metadata(&log)
        .map(|m| m.len() > ROTATE_BYTES)
        .unwrap_or(false)
    {
        let _ = fs::rename(&log, dir.join(format!("{}.jsonl.1", tool.arg())));
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let mut line = Map::new();
    line.insert("ts".into(), json!(ts));
    line.extend(rec);
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&log) {
        if writeln!(f, "{}", Value::Object(line)).is_ok() {
            let _ = fs::write(&last_path, body);
        }
    }
}

/// `! $7.40 · context 72% → /compact`, or nothing.
fn warning(tool: Tool, cfg: &Config, input: &Value, data: &Path) -> Option<String> {
    if !cfg.warnings {
        return None;
    }
    let mut parts = Vec::new();
    let mut advise = false;
    if let Some(c) = session_cost(tool, input) {
        if cfg.warn_cost_usd > 0.0 && c >= cfg.warn_cost_usd {
            parts.push(format!("${c:.2}"));
        }
    }
    let flagged: Option<f64> = session_id(input).and_then(|id| {
        let flags: HashMap<String, Value> =
            fs::read_to_string(data.join("statusline").join("flags.json"))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())?;
        flags.get(id).map(|f| num(f.get("pct")).unwrap_or(0.0))
    });
    let pct = context_pct(input).or(flagged.filter(|p| *p > 0.0));
    if let Some(p) = pct.filter(|p| *p >= cfg.context_warn_pct) {
        parts.push(format!("context {p:.0}%"));
        advise = true;
    } else if flagged.is_some() {
        parts.push("context".into());
        advise = true;
    }
    if parts.is_empty() {
        return None;
    }
    let mut s = format!("! {}", parts.join(" · "));
    if advise {
        s.push_str(" → ");
        s.push_str(tool.advice());
    }
    Some(s)
}

fn default_line(tool: Tool, input: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(m) = input
        .pointer("/model/display_name")
        .or_else(|| input.pointer("/model/id"))
        .and_then(Value::as_str)
    {
        parts.push(m.to_string());
    }
    match tool {
        Tool::Claude => {
            for (k, label) in [("five_hour", "5h"), ("seven_day", "7d")] {
                if let Some(u) = input
                    .pointer(&format!("/rate_limits/{k}/used_percentage"))
                    .and_then(Value::as_f64)
                {
                    parts.push(format!("{label} {u:.0}%"));
                }
            }
        }
        Tool::Antigravity => {
            if let Some(q) = input.get("quota").and_then(Value::as_object) {
                for (id, b) in q.iter().take(2) {
                    if let Some(f) = num(b.get("remaining_fraction")) {
                        parts.push(format!("{id} {:.0}%", (1.0 - f) * 100.0));
                    }
                }
            }
        }
    }
    if let Some(c) = session_cost(tool, input) {
        parts.push(format!("${c:.2}"));
    }
    parts.join(" · ")
}

fn shell(cmd: &str) -> Command {
    #[cfg(windows)]
    {
        // Claude Code runs status lines with Git Bash on Windows when it is installed. The
        // `bash.exe` in the Windows folder is the WSL launcher, which fails without a distro and
        // runs in Linux otherwise: skip it.
        let windir = std::env::var_os("SystemRoot")
            .or_else(|| std::env::var_os("windir"))
            .map(|w| w.to_string_lossy().to_lowercase());
        let bash = std::env::var_os("PATH").and_then(|p| {
            std::env::split_paths(&p)
                .filter(|d| {
                    let d = d.to_string_lossy().to_lowercase();
                    !windir.as_deref().is_some_and(|w| d.starts_with(w))
                        && !d.contains("windowsapps")
                })
                .map(|d| d.join("bash.exe"))
                .find(|b| b.is_file())
        });
        if let Some(bash) = bash {
            let mut c = Command::new(bash);
            c.arg("-c").arg(cmd);
            return c;
        }
        let mut c = Command::new("cmd");
        c.arg("/C").arg(cmd);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("sh");
        c.arg("-c").arg(cmd);
        c
    }
}

fn run_previous(cmd: &str, stdin: &[u8]) -> Option<String> {
    let mut child = shell(cmd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(stdin);
    }
    let out = child.wait_with_output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

fn main() {
    let args = parse_args();
    let mut raw = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut raw);
    let input: Value = serde_json::from_slice(&raw).unwrap_or(Value::Null);
    let cfg = load_config(&args.data, args.tool);

    if let Some(rec) = record(args.tool, &input) {
        write_snapshot(&args.data, args.tool, rec);
    }
    let warn = warning(args.tool, &cfg, &input, &args.data);
    let body = match cfg.previous.as_deref() {
        Some(cmd) => run_previous(cmd, &raw).unwrap_or_default(),
        None => default_line(args.tool, &input),
    };
    let mut out = std::io::stdout().lock();
    let _ = match (warn, body.is_empty()) {
        (Some(w), true) => writeln!(out, "{w}"),
        (Some(w), false) => {
            // Prefix the first line only; multi-line status lines keep their layout.
            let mut lines = body.splitn(2, '\n');
            let first = lines.next().unwrap_or_default();
            match lines.next() {
                Some(rest) => writeln!(out, "{w} · {first}\n{rest}"),
                None => writeln!(out, "{w} · {first}"),
            }
        }
        (None, _) => writeln!(out, "{body}"),
    };
}
