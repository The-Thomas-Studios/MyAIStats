//! Spawns `myaistats-mcp` over stdio against a fixture database, lists the tools and calls
//! each one; checks that the database file is left untouched.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use myaistats_core::api::Core;
use myaistats_core::db::{Db, RowCtx};
use myaistats_core::env::{Env, Os};
use myaistats_core::model::{LimitSnapshot, Tokens, UsageEvent};
use myaistats_core::query::CostMode;
use serde_json::{json, Value};

const DAY: i64 = 86_400_000;
/// 2025-06-02 00:00 UTC.
const JUNE_2: i64 = 1_748_822_400_000;

fn ev(source: &str, id: &str, session: &str, project: &Path, ts: i64, cost: f64) -> UsageEvent {
    let mut e = UsageEvent::new(source, id.to_string(), "claude-sonnet-4-20250514", ts);
    e.session_id = Some(session.into());
    e.project_path = Some(project.to_string_lossy().into_owned());
    e.tokens = Tokens {
        input: 1000,
        output: 100,
        ..Default::default()
    };
    e.cost_reported = Some(cost);
    e
}

/// Writes the fixture database the way the app does and returns "now".
fn fixture(db_path: &Path, project_a: &Path, project_b: &Path) -> i64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    // A few minutes ago but never before UTC midnight: today, and the session is active.
    let step = (now % DAY).min(10 * 60_000) / 2;
    let today = now - step;
    let home = db_path.parent().unwrap();
    let core = Core::open(db_path, Env::with_home(home, Os::Linux)).unwrap();
    let mut st = core.settings();
    st.timezone = "UTC".into();
    st.cost_mode = CostMode::Reported;
    st.statusline_warn_usd = 5.0;
    st.day_warn_usd = 5.0;
    st.limit_threshold = 80.0;
    core.call("settings_set", json!({ "settings": st }))
        .unwrap();
    let events = [
        ev(
            "codex",
            "c1",
            "sess-june-codex",
            project_b,
            JUNE_2 + 9 * 3_600_000,
            3.0,
        ),
        ev(
            "claude_code",
            "j1",
            "sess-june-claude",
            project_a,
            JUNE_2 + DAY + 9 * 3_600_000,
            2.0,
        ),
        ev(
            "claude_code",
            "n1",
            "sess-now",
            project_a,
            today - step,
            2.5,
        ),
        ev("claude_code", "n2", "sess-now", project_a, today, 4.0),
    ];
    let mut db = Db::open(db_path).unwrap();
    let b = core.bucketer();
    let prices = core.prices();
    let tx = db.transaction().unwrap();
    let ctx = RowCtx {
        bucketer: &b,
        prices: &prices,
        machine: "",
        file_id: None,
    };
    Db::upsert_events(&tx, &events, &ctx).unwrap();
    Db::rebuild_all_sessions(&tx).unwrap();
    Db::rebuild_all_rollups(&tx).unwrap();
    tx.commit().unwrap();
    drop(db);
    core.store_limits(&[LimitSnapshot {
        tool: "claude_code".into(),
        window: "5h".into(),
        used_percent: Some(95.0),
        window_minutes: Some(300),
        resets_at: Some(now + 3_600_000),
        observed_at: now - 60_000,
        is_estimate: false,
        origin: "claude_statusline".into(),
        plan: None,
    }])
    .unwrap();
    now
}

struct Client {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    next_id: i64,
}

impl Client {
    fn spawn(db: &Path, cwd: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_myaistats-mcp"))
            .arg("--db")
            .arg(db)
            .current_dir(cwd)
            .env_remove("MYAISTATS_DB")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn myaistats-mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            stdin,
            lines: rx,
            next_id: 1,
        }
    }

    fn send(&mut self, msg: Value) {
        writeln!(self.stdin, "{msg}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let line = self
                .lines
                .recv_timeout(Duration::from_secs(20))
                .expect("server answers");
            let v: Value = serde_json::from_str(&line).expect("one JSON message per line");
            if v["id"] == id {
                assert!(v.get("error").is_none(), "{method}: {v}");
                return v["result"].clone();
            }
        }
    }

    fn call(&mut self, name: &str, args: Value) -> Value {
        let r = self.request("tools/call", json!({ "name": name, "arguments": args }));
        assert_eq!(r["isError"], false, "{name}: {r}");
        // Structured content and the text block carry the same JSON.
        let text: Value = serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text, r["structuredContent"]);
        let v = r["structuredContent"].clone();
        assert!(v["warnings"].is_array(), "{name}: no warnings field");
        v
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn warnings(v: &Value) -> Vec<String> {
    v["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap().to_string())
        .collect()
}

fn close(v: &Value, want: f64) -> bool {
    (v.as_f64().unwrap() - want).abs() < 1e-6
}

#[test]
fn tools_over_stdio() {
    let dir = tempfile::tempdir().unwrap();
    let project_a = dir.path().join("project-a");
    let project_b = dir.path().join("project-b");
    std::fs::create_dir_all(project_a.join("src")).unwrap();
    std::fs::create_dir_all(&project_b).unwrap();
    let db = dir.path().join("myaistats.db");
    fixture(&db, &project_a, &project_b);
    let before = std::fs::read(&db).unwrap();

    // The server runs in a folder inside project-a, as Claude Code would start it.
    let mut c = Client::spawn(&db, &project_a.join("src"));
    let init = c.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "stdio-test", "version": "0" }
        }),
    );
    assert_eq!(init["serverInfo"]["name"], "myaistats");
    assert!(init["capabilities"]["tools"].is_object());
    c.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));

    let list = c.request("tools/list", json!({}));
    let mut names: Vec<&str> = list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "get_extra_usage",
            "get_forecast",
            "get_limits",
            "get_resets",
            "get_savings",
            "get_session_cost",
            "get_spend",
            "top_sessions"
        ]
    );
    for t in list["tools"].as_array().unwrap() {
        assert_eq!(t["annotations"]["readOnlyHint"], true);
        assert_eq!(t["inputSchema"]["type"], "object");
    }

    // get_spend: today and a fixed range, grouped by tool.
    let v = c.call("get_spend", json!({}));
    assert!(close(&v["costUsd"], 6.5), "{v}");
    assert_eq!(v["requests"], 2);
    let w = warnings(&v);
    assert!(
        w.iter().any(|s| s.starts_with("Today's spend is $6.50")),
        "{w:?}"
    );
    assert!(
        w.iter().any(|s| s.contains("session already cost $6.50")),
        "{w:?}"
    );
    assert!(w.iter().any(|s| s.contains("5-hour limit at 95%")), "{w:?}");

    let v = c.call(
        "get_spend",
        json!({ "period": "range", "from": "2025-06-01", "to": "2025-06-30", "group_by": "tool" }),
    );
    assert!(close(&v["costUsd"], 5.0), "{v}");
    assert_eq!(v["tokens"]["total"], 2200);
    let groups = v["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    let codex = groups.iter().find(|g| g["key"] == "codex").unwrap();
    assert!(close(&codex["costUsd"], 3.0));

    // get_limits: the real 5-hour window.
    let v = c.call("get_limits", json!({}));
    let win = v["windows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["window"] == "5h" && w["tool"] == "claude_code")
        .expect("5h window")
        .clone();
    assert_eq!(win["usedPercent"], 95.0);
    assert!(win["resetsAt"].is_string());

    // get_forecast answers with its cost basis.
    let v = c.call("get_forecast", json!({}));
    assert_eq!(v["costBasis"], "as reported by the tools");

    // get_session_cost: the server's working directory picks the current session.
    let v = c.call("get_session_cost", json!({}));
    assert_eq!(v["sessionId"], "sess-now");
    assert!(close(&v["costUsd"], 6.5));
    assert_eq!(v["active"], true);
    assert!(warnings(&v)
        .iter()
        .any(|s| s.starts_with("This Claude session already cost $6.50")));
    let v = c.call(
        "get_session_cost",
        json!({ "session_id": "sess-june-codex" }),
    );
    assert_eq!(v["tool"], "codex");
    assert!(close(&v["costUsd"], 3.0));
    let v = c.call(
        "get_session_cost",
        json!({ "cwd": project_b.to_string_lossy() }),
    );
    assert_eq!(v["sessionId"], "sess-june-codex");

    // top_sessions over all data, by cost.
    let v = c.call("top_sessions", json!({ "period": "all", "limit": 2 }));
    let ids: Vec<&str> = v["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["sessionId"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["sess-now", "sess-june-codex"]);

    // get_savings answers for June 2025.
    let v = c.call(
        "get_savings",
        json!({ "period": "range", "from": "2025-06-01", "to": "2025-06-30" }),
    );
    assert_eq!(v["period"]["from"], "2025-06-01");
    assert!(v["recommendations"].is_array());

    // Errors reach the caller as tool errors, not protocol errors.
    let r = c.request(
        "tools/call",
        json!({ "name": "get_spend", "arguments": { "period": "decade" } }),
    );
    assert_eq!(r["isError"], true);
    assert!(r["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("unknown period"));

    drop(c);
    assert_eq!(
        std::fs::read(&db).unwrap(),
        before,
        "the database was modified"
    );
}

#[test]
fn a_missing_database_fails_without_creating_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("missing.db");
    let out = Command::new(env!("CARGO_BIN_EXE_myaistats-mcp"))
        .arg("--db")
        .arg(&db)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot open the MyAIStats database"));
    assert!(!db.exists());
}

#[test]
fn the_server_cannot_write_to_the_database() {
    // Open the fixture the way the server does and try to write.
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("myaistats.db");
    fixture(&db, &dir.path().join("a"), &dir.path().join("b"));
    let core = Core::open_read_only(&db, Env::with_home(dir.path(), Os::Linux)).unwrap();
    assert!(core.is_read_only());
    let st = core.settings();
    let err = core
        .call("settings_set", json!({ "settings": st }))
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("readonly") || format!("{err:#}").contains("read-only"),
        "{err:#}"
    );
}
