use super::*;
use crate::agents::store;
use crate::db::Db;
use crate::model::{Activity, Mark, ToolCall, ToolResult, UsageEvent};
use crate::testutil;
use crate::tz::Bucketer;

const T0: i64 = 1_797_000_000_000;
const S: i64 = 1000;

#[test]
fn a_clean_session_scores_100() {
    let (s, p) = score(&Signals {
        requests: 20,
        calls: 30,
        ..Default::default()
    });
    assert_eq!((s, grade(s)), (100, "A"));
    assert!(p.is_empty());
}

#[test]
fn penalties_add_up_and_are_capped() {
    let (s, p) = score(&Signals {
        requests: 50,
        calls: 100,
        repeats: 20,      // 80 → capped at 25
        rereads: 3,       // 6
        compactions: 2,   // 16
        failed: 15,       // 15% failed → (0.15 - 0.05) × 100 = 10
        api_errors: 1,    // 2
        interruptions: 1, // 5
    });
    assert_eq!(s, 100 - 25 - 6 - 16 - 10 - 2 - 5);
    assert_eq!(grade(s), "F");
    // The biggest reason comes first.
    assert_eq!(p[0].kind, "loops");
    assert_eq!(p[0].points, 25);
}

#[test]
fn grades_have_fixed_bands() {
    assert_eq!(grade(90), "A");
    assert_eq!(grade(89), "B");
    assert_eq!(grade(70), "C");
    assert_eq!(grade(60), "D");
    assert_eq!(grade(59), "F");
}

#[test]
fn repeats_and_rereads_count_beyond_the_second() {
    let calls = [
        ("read", Some("h1"), Some("a.rs")),
        ("read", Some("h1"), Some("a.rs")),
        ("read", Some("h1"), Some("a.rs")),
        ("read", Some("h2"), Some("a.rs")),
        ("edit", Some("h3"), Some("a.rs")),
        ("command", Some("h4"), None),
    ];
    // h1 three times → one repeat; a.rs read four times → two rereads.
    assert_eq!(repeats_and_rereads(calls.into_iter()), (1, 2));
}

#[test]
fn rules_are_suggested_only_from_clear_answers() {
    let t = |tool: &str, asked: i64, allowed: i64, denied: i64| PermissionTool {
        tool: tool.into(),
        asked,
        allowed,
        denied,
        ..Default::default()
    };
    let (allow, deny, shell) = suggest(&[
        t("WebFetch", 4, 4, 0),
        t("mcp__github__create_issue", 3, 3, 0),
        t("Write", 5, 4, 1),
        t("mcp__db__drop", 2, 0, 2),
        t("Bash", 9, 9, 0),
        t("WebSearch", 2, 2, 0),
    ]);
    assert_eq!(allow, ["WebFetch", "mcp__github__create_issue"]);
    assert_eq!(deny, ["mcp__db__drop"]);
    assert_eq!(shell, 9);
}

#[test]
fn mcp_server_names_compare_in_one_form() {
    assert_eq!(
        mcp_server("mcp__claude-artifacts__publish").as_deref(),
        Some("claude_artifacts")
    );
    assert_eq!(server_key("Claude_Docs"), "claude_docs");
    assert_eq!(mcp_server("Read"), None);
}

// ------------------------------------------------------------------------------ database

fn req(key: &str, session: &str, ts: i64, cost: f64, sub: bool) -> UsageEvent {
    let mut e = UsageEvent::new("claude_code", key, "claude-sonnet-4-5", ts);
    e.session_id = Some(session.into());
    e.project_path = Some("/home/demo/project-a".into());
    e.tokens.input = 100;
    e.tokens.cache_read = 20_000;
    e.tokens.output = 50;
    e.cost_reported = Some(cost);
    e.is_subagent = sub;
    e
}

fn call(id: &str, key: &str, ts: i64, name: &str, hash: &str) -> ToolCall {
    ToolCall {
        source: "claude_code".into(),
        call_id: id.into(),
        session_id: Some("s1".into()),
        event_key: Some(key.into()),
        ts,
        name: name.into(),
        kind: crate::agents::action_kind(name).into(),
        file_path: None,
        input_hash: Some(hash.into()),
    }
}

fn mark(ts: i64, kind: &str, name: &str, detail: Option<&str>, value: i64, value2: i64) -> Mark {
    Mark {
        source: "claude_code".into(),
        session_id: "s1".into(),
        ts,
        kind: kind.into(),
        name: name.into(),
        detail: detail.map(Into::into),
        value,
        value2,
        agent: None,
    }
}

/// One session: six main requests, two subagent requests, a failed call, a refused call, an
/// interrupted call, an auto compaction, CLAUDE.md and two MCP servers in the context.
fn fixture() -> Db {
    let mut events: Vec<UsageEvent> = (0..6)
        .map(|i| req(&format!("k{i}"), "s1", T0 + i * 60 * S, 1.0, false))
        .collect();
    events.push(req("sub1", "s1", T0 + 70 * S, 0.5, true));
    events.push(req("sub2", "s1", T0 + 80 * S, 0.5, true));
    let mut db = testutil::db_with(&events, "UTC");
    let a = Activity {
        calls: vec![
            call("c1", "k1", T0 + 60 * S, "Bash", "h1"),
            call("c2", "k2", T0 + 120 * S, "WebFetch", "h2"),
            call("c3", "k2", T0 + 120 * S, "Read", "h3"),
            call("c4", "k3", T0 + 180 * S, "Edit", "h4"),
            call("c5", "k4", T0 + 240 * S, "mcp__github__get_issue", "h5"),
            call("t1", "k0", T0, "Task", "h6"),
        ],
        results: vec![ToolResult {
            source: "claude_code".into(),
            call_id: "c1".into(),
            tokens: 1000,
            is_error: true,
        }],
        marks: vec![
            mark(T0 + 130 * S, "permission", "deny", Some("c2"), 0, 1),
            mark(T0 + 200 * S, "interrupt", "", Some("c4"), 0, 0),
            mark(T0 + 250 * S, "permission", "allow", Some("c5"), 0, 1),
            mark(T0 + 290 * S, "compact", "auto", None, 150_000, 20_000),
            mark(
                T0,
                "ctx",
                "instructions",
                Some("/home/demo/project-a/CLAUDE.md"),
                3_000,
                0,
            ),
            mark(T0, "ctx", "mcp", Some("github"), 1_000, 0),
            mark(T0, "ctx", "mcp", Some("Figma"), 4_000, 0),
            mark(T0, "skills_listed", "", Some("pdf\ndocx"), 0, 0),
            mark(T0, "ctx", "skills", None, 400, 2),
            mark(T0 + 10 * S, "skill", "pdf", Some("x"), 0, 0),
            mark(T0, "task", "Explore", Some("t1"), 0, 0),
            mark(T0 + 65 * S, "spawn", "agent1", Some("t1"), 0, 0),
        ],
        agents: vec![
            ("sub1".into(), "agent1".into()),
            ("sub2".into(), "agent1".into()),
        ],
        ..Default::default()
    };
    let tx = db.transaction().unwrap();
    store(&tx, &a).unwrap();
    store(&tx, &a).unwrap();
    tx.commit().unwrap();
    db
}

fn run(db: &Db) -> Efficiency {
    let prices = PriceBook::load_default();
    report(
        &db.conn,
        &Filters::default(),
        CostMode::Reported,
        &prices,
        &Bucketer::from_name("UTC"),
        T0 + 86_400_000,
    )
    .unwrap()
}

#[test]
fn losses_split_each_request_over_its_calls() {
    let r = run(&fixture());
    let l = &r.losses;
    assert_eq!((l.failed_calls, l.refused_calls, l.interrupted), (1, 1, 1));
    // c2 shares k2 ($1) with c3: half of it is lost.
    assert!((l.refused_cost - 0.5).abs() < 1e-9);
    // c4 is alone in k3.
    assert!((l.interrupted_cost - 1.0).abs() < 1e-9);
    // c1 is alone in k1, plus its 1000-token error read back at the cache price.
    assert!(l.failed_cost > 1.0 && l.failed_cost < 1.01);
    assert!((l.share - l.cost / 7.0).abs() < 1e-9);
    assert_eq!(l.sessions.len(), 1);
}

#[test]
fn compactions_and_their_cost() {
    let c = run(&fixture()).compactions;
    assert_eq!(
        (c.auto, c.manual, c.sessions, c.compacted_sessions),
        (1, 0, 1, 1)
    );
    assert_eq!(c.tokens, 170_000);
    assert!(c.cost > 0.0);
    assert_eq!(c.projects[0].compactions, 1);
}

#[test]
fn permissions_count_waits_and_suggest_nothing_from_one_answer() {
    let p = run(&fixture()).permissions;
    assert_eq!((p.asked, p.allowed, p.denied, p.blocked), (2, 1, 1, 0));
    // c2 waited 10 s, c5 waited 10 s.
    assert_eq!(p.wait_ms, 20_000);
    assert!(p.allow.is_empty() && p.deny.is_empty());
}

#[test]
fn context_parts_are_priced_per_request() {
    let r = run(&fixture());
    let c = &r.context;
    let md = c
        .parts
        .iter()
        .find(|p| p.category == "instructions")
        .unwrap();
    assert_eq!((md.tokens, md.sessions, md.requests), (3_000, 1, 8));
    assert!(md.cost > 0.0);
    assert_eq!(c.start_tokens, 20_100);
    assert!(c.tips.iter().any(|t| t.kind == "trim_file"));
}

#[test]
fn loaded_but_unused_servers_and_skills_are_listed() {
    let u = run(&fixture()).unused;
    let get = |kind: &str, name: &str| {
        u.items
            .iter()
            .find(|i| i.kind == kind && server_key(&i.name) == server_key(name))
            .unwrap()
            .clone()
    };
    assert_eq!(
        (get("mcp", "github").loaded, get("mcp", "github").uses),
        (1, 1)
    );
    assert_eq!(
        (get("mcp", "Figma").loaded, get("mcp", "Figma").uses),
        (1, 0)
    );
    assert_eq!(
        (get("skill", "pdf").uses, get("skill", "docx").uses),
        (1, 0)
    );
    assert_eq!(get("skill", "docx").tokens, 200);
}

#[test]
fn health_grades_long_sessions() {
    let h = run(&fixture()).health;
    assert_eq!(h.grades.iter().sum::<i64>(), 1);
    let w = &h.worst[0];
    assert!(w.score < 90);
    assert!(w.penalties.iter().any(|p| p.kind == "compactions"));
}

#[test]
fn the_tree_splits_main_and_subagents() {
    let t = session_tree(&fixture().conn, "claude_code", "s1", CostMode::Reported).unwrap();
    assert!(t.split);
    assert_eq!(t.nodes.len(), 2);
    let sub = t.nodes.iter().find(|n| n.id == "agent1").unwrap();
    assert_eq!(sub.kind.as_deref(), Some("Explore"));
    assert_eq!(sub.parent.as_deref(), Some(""));
    assert_eq!(sub.requests, 2);
    assert!((t.main_cost - 6.0).abs() < 1e-9 && (t.sub_cost - 1.0).abs() < 1e-9);
}

#[test]
fn tools_without_agent_ids_get_one_subagent_node() {
    let events = [
        req("a", "s9", T0, 1.0, false),
        req("b", "s9", T0 + S, 1.0, true),
    ];
    let db = testutil::db_with(&events, "UTC");
    let t = session_tree(&db.conn, "claude_code", "s9", CostMode::Reported).unwrap();
    assert!(!t.split);
    assert!(t.nodes.iter().any(|n| n.id == "subagents"));
}
