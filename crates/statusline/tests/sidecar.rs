//! Runs the built helper like Claude Code / Antigravity CLI do: JSON on stdin, one line out.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_myaistats-statusline");

/// Shape of the documented Claude Code status-line input (placeholder values).
fn claude_input(cost: f64, ctx_used: u64) -> String {
    format!(
        r#"{{
  "hook_event_name": "Status",
  "session_id": "abc123",
  "transcript_path": "/home/demo/.claude/projects/-home-demo-project-a/abc123.jsonl",
  "cwd": "/home/demo/project-a",
  "model": {{ "id": "claude-opus-4-5", "display_name": "Opus" }},
  "workspace": {{ "current_dir": "/home/demo/project-a", "project_dir": "/home/demo/project-a" }},
  "version": "2.1.0",
  "output_style": {{ "name": "default" }},
  "cost": {{ "total_cost_usd": {cost}, "total_duration_ms": 45000, "total_api_duration_ms": 2300,
             "total_lines_added": 156, "total_lines_removed": 23 }},
  "context_window": {{ "total_input_tokens": 15234, "total_output_tokens": 4521, "context_window_size": 200000,
                      "current_usage": {{ "input_tokens": {ctx_used}, "output_tokens": 1200,
                                         "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0 }} }},
  "rate_limits": {{ "five_hour": {{ "used_percentage": 62.5, "resets_at": 1765000000 }},
                    "seven_day": {{ "used_percentage": 21, "resets_at": 1765400000 }} }}
}}"#
    )
}

/// Shape of the documented Antigravity CLI status-line input (placeholder values).
const ANTIGRAVITY: &str = r#"{
  "session_id": "ag-1",
  "model": { "id": "gemini-3-pro", "display_name": "Gemini 3 Pro" },
  "plan_tier": "pro",
  "quota": { "gemini-weekly": { "remaining_fraction": 0.4, "reset_time": "2026-12-20T00:00:00Z", "reset_in_seconds": 400000 },
             "flash-daily": { "remaining_amount": 120, "reset_in_seconds": 3600, "disabled": true } },
  "cost": { "total_usd": 0.42, "subagent_usd": 0.0, "estimated": true },
  "context_window": { "current_usage": { "input_tokens": 1000, "output_tokens": 10,
                      "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0 } }
}"#;

fn run(data: &Path, tool: &str, input: &str) -> (String, Duration) {
    let t = Instant::now();
    let mut child = Command::new(BIN)
        .args(["--tool", tool, "--data"])
        .arg(data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    (String::from_utf8(out.stdout).unwrap(), t.elapsed())
}

fn config(data: &Path, tool: &str, body: &str) {
    fs::create_dir_all(data.join("statusline")).unwrap();
    fs::write(data.join("statusline").join(format!("{tool}.json")), body).unwrap();
}

fn lines(p: &Path) -> usize {
    fs::read_to_string(p)
        .map(|t| t.lines().count())
        .unwrap_or(0)
}

#[test]
fn claude_snapshot_and_default_line() {
    let d = tempfile::tempdir().unwrap();
    let (out, _) = run(d.path(), "claude", &claude_input(1.23, 15_000));
    assert_eq!(out.trim(), "Opus · 5h 62% · 7d 21% · $1.23");
    let log = d.path().join("snapshots/claude.jsonl");
    let text = fs::read_to_string(&log).unwrap();
    assert!(text.contains("\"five_hour\"") && text.contains("\"session_id\":\"abc123\""));
    assert!(!text.contains("/home/demo"), "no paths are recorded");
    // Unchanged values → nothing appended.
    run(d.path(), "claude", &claude_input(1.23, 15_000));
    assert_eq!(lines(&log), 1);
    run(d.path(), "claude", &claude_input(1.50, 15_000));
    assert_eq!(lines(&log), 2);
}

#[test]
fn chains_previous_command_with_same_stdin() {
    let d = tempfile::tempdir().unwrap();
    config(d.path(), "claude", r#"{"previous": "echo previous-line"}"#);
    let (out, _) = run(d.path(), "claude", &claude_input(0.1, 10));
    assert_eq!(out.trim(), "previous-line");
    #[cfg(unix)]
    {
        config(
            d.path(),
            "claude",
            r#"{"previous": "grep -o abc123 | head -1"}"#,
        );
        let (out, _) = run(d.path(), "claude", &claude_input(0.1, 10));
        assert_eq!(out.trim(), "abc123");
    }
}

#[test]
fn warns_above_thresholds_only() {
    let d = tempfile::tempdir().unwrap();
    config(
        d.path(),
        "claude",
        r#"{"warnCostUsd": 5, "contextWarnPct": 60}"#,
    );
    let (below, _) = run(d.path(), "claude", &claude_input(4.99, 100_000));
    assert!(!below.contains('!'), "{below}");
    let (cost, _) = run(d.path(), "claude", &claude_input(7.4, 100_000));
    assert!(cost.starts_with("! $7.40 · Opus"), "{cost}");
    let (both, _) = run(d.path(), "claude", &claude_input(7.4, 144_000));
    assert!(
        both.starts_with("! $7.40 · context 72% → /compact · Opus"),
        "{both}"
    );
    // A session the app flagged gets the advice even without context data.
    fs::write(
        d.path().join("statusline/flags.json"),
        r#"{"ag-1": {"pct": 81}}"#,
    )
    .unwrap();
    config(d.path(), "antigravity", r#"{"warnCostUsd": 0}"#);
    let (ag, _) = run(d.path(), "antigravity", ANTIGRAVITY);
    assert!(ag.starts_with("! context 81% → new session"), "{ag}");
    config(
        d.path(),
        "claude",
        r#"{"warnCostUsd": 5, "warnings": false}"#,
    );
    let (off, _) = run(d.path(), "claude", &claude_input(70.0, 190_000));
    assert!(!off.contains('!'));
}

#[test]
fn antigravity_quota_snapshot() {
    let d = tempfile::tempdir().unwrap();
    let (out, _) = run(d.path(), "antigravity", ANTIGRAVITY);
    assert!(
        out.contains("Gemini 3 Pro") && out.contains("gemini-weekly 60%"),
        "{out}"
    );
    let text = fs::read_to_string(d.path().join("snapshots/antigravity.jsonl")).unwrap();
    assert!(text.contains("\"gemini-weekly\"") && text.contains("\"plan_tier\":\"pro\""));
}

#[test]
fn garbage_input_never_fails() {
    let d = tempfile::tempdir().unwrap();
    let (out, _) = run(d.path(), "claude", "not json at all");
    assert_eq!(out.trim(), "");
    let (_, _) = run(
        Path::new("/nonexistent/dir/that/cannot/be/created"),
        "claude",
        &claude_input(1.0, 1),
    );
}

#[test]
fn runs_under_50_ms() {
    let d = tempfile::tempdir().unwrap();
    let input = claude_input(1.0, 1000);
    run(d.path(), "claude", &input); // warm the page cache
    let mut times: Vec<Duration> = (0..7).map(|_| run(d.path(), "claude", &input).1).collect();
    times.sort();
    let median = times[3];
    eprintln!("median run time: {median:?}");
    assert!(median < Duration::from_millis(50), "median {median:?}");
}
