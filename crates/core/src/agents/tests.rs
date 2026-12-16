use super::*;

#[test]
fn tool_names_map_to_action_kinds() {
    assert_eq!(action_kind("Read"), "read");
    assert_eq!(action_kind("apply_patch"), "edit");
    assert_eq!(action_kind("shell"), "command");
    assert_eq!(action_kind("Grep"), "search");
    assert_eq!(action_kind("WebFetch"), "web");
    assert_eq!(action_kind("Task"), "agent");
    assert_eq!(action_kind("mcp__github__get_issue"), "mcp");
    assert_eq!(action_kind("TodoWrite"), "other");
}

use crate::db::Db;
use crate::model::{ApiError, Timing, ToolCall, ToolResult, UsageEvent};
use crate::testutil;
use crate::tz::Bucketer;

const T0: i64 = 1_797_000_000_000; // Fri 2026-12-11 14:40 UTC
const S: i64 = 1000;

fn req(key: &str, session: &str, ts: i64, output: i64, cost: f64) -> UsageEvent {
    let mut e = UsageEvent::new("claude_code", key, "claude-sonnet-4-5", ts);
    e.session_id = Some(session.into());
    e.project_path = Some("/home/demo/project-a".into());
    e.tokens.input = 100;
    e.tokens.output = output;
    e.cost_reported = Some(cost);
    e
}

fn call(
    id: &str,
    key: &str,
    session: &str,
    ts: i64,
    name: &str,
    hash: &str,
    file: Option<&str>,
) -> ToolCall {
    ToolCall {
        source: "claude_code".into(),
        call_id: id.into(),
        session_id: Some(session.into()),
        event_key: Some(key.into()),
        ts,
        name: name.into(),
        kind: action_kind(name).into(),
        file_path: file.map(Into::into),
        input_hash: Some(hash.into()),
    }
}

fn result(id: &str, tokens: i64) -> ToolResult {
    ToolResult {
        source: "claude_code".into(),
        call_id: id.into(),
        tokens,
        is_error: false,
    }
}

/// Session s1: four identical reads of main.rs (a loop), one edit and a reply; session s2:
/// one read of main.rs and a search.
fn fixture() -> Db {
    let events = [
        req("k1", "s1", T0, 10, 1.0),
        req("k2", "s1", T0 + 10 * S, 10, 1.0),
        req("k3", "s1", T0 + 20 * S, 10, 1.0),
        req("k4", "s1", T0 + 30 * S, 10, 1.0),
        req("k5", "s1", T0 + 40 * S, 100, 2.0),
        req("k6", "s1", T0 + 50 * S, 300, 3.0),
        req("k7", "s2", T0 + 60 * S, 10, 0.5),
    ];
    let mut db = testutil::db_with(&events, "UTC");
    let main = Some("/home/demo/project-a/src/main.rs");
    let a = Activity {
        calls: vec![
            call("c1", "k1", "s1", T0, "Read", "h1", main),
            call("c2", "k2", "s1", T0 + 10 * S, "Read", "h1", main),
            call("c3", "k3", "s1", T0 + 20 * S, "Read", "h1", main),
            call("c4", "k4", "s1", T0 + 30 * S, "Read", "h1", main),
            call("c5", "k5", "s1", T0 + 40 * S, "Edit", "h2", main),
            call("c7", "k7", "s2", T0 + 60 * S, "Read", "h1", main),
            call("c8", "k7", "s2", T0 + 60 * S, "Grep", "h3", None),
        ],
        // A result may be stored before its call.
        results: vec![
            result("c1", 500),
            result("c2", 500),
            result("c7", 500),
            result("c8", 40),
        ],
        errors: vec![
            ApiError {
                source: "claude_code".into(),
                session_id: Some("s1".into()),
                ts: T0 + 45 * S,
                kind: "overloaded".into(),
            },
            ApiError {
                source: "claude_code".into(),
                session_id: Some("s1".into()),
                ts: T0 + 46 * S,
                kind: "rate_limit".into(),
            },
        ],
        timings: vec![
            Timing {
                event_key: "k5".into(),
                first_ms: 1000,
                last_ms: 5000,
            },
            Timing {
                event_key: "k6".into(),
                first_ms: 2000,
                last_ms: 7000,
            },
            Timing {
                event_key: "k7".into(),
                first_ms: 500,
                last_ms: 3000,
            },
        ],
        ..Default::default()
    };
    let late = Activity {
        results: vec![result("c3", 500)],
        ..Default::default()
    };
    let tx = db.transaction().unwrap();
    store(&tx, &late).unwrap();
    store(&tx, &a).unwrap();
    // Stored twice: nothing changes.
    store(&tx, &a).unwrap();
    tx.commit().unwrap();
    db
}

#[test]
fn calls_and_results_meet_in_any_order() {
    let db = fixture();
    let (n, tokens): (i64, i64) = db
        .conn
        .query_row(
            "SELECT count(*), sum(result_tokens) FROM tool_call",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((n, tokens), (7, 2040));
    let errors: i64 = db
        .conn
        .query_row("SELECT count(*) FROM api_error", [], |r| r.get(0))
        .unwrap();
    assert_eq!(errors, 2);
}

#[test]
fn spend_is_split_by_action_kind() {
    let db = fixture();
    let a = by_action(
        &db.conn,
        &Filters::default(),
        CostMode::Reported,
        &crate::tz::Bucketer::from_name("UTC"),
    )
    .unwrap();
    let get = |k: &str| a.iter().find(|x| x.kind == k).cloned().unwrap_or_default();
    assert!((get("read").cost - 4.25).abs() < 1e-9, "{a:?}");
    assert_eq!(get("read").calls, 5);
    assert_eq!(get("read").result_tokens, 2000);
    assert!((get("search").cost - 0.25).abs() < 1e-9);
    assert!((get("edit").cost - 2.0).abs() < 1e-9);
    // A request with no tool call is a reply.
    assert!((get("reply").cost - 3.0).abs() < 1e-9);
    assert!((get("reply").requests - 1.0).abs() < 1e-9);
    let total: f64 = a.iter().map(|x| x.cost).sum();
    assert!((total - 9.5).abs() < 1e-9);
    // Display order follows KINDS.
    assert_eq!(a[0].kind, "read");
}

#[test]
fn identical_calls_in_a_row_are_a_loop() {
    let db = fixture();
    let b = Bucketer::from_name("UTC");
    let l = loops(&db.conn, &Filters::default(), CostMode::Reported, &b, 10).unwrap();
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0].session_id, "s1");
    assert_eq!(l[0].name, "Read");
    assert!(l[0].identical);
    assert_eq!(l[0].calls, 4);
    assert!((l[0].cost - 4.0).abs() < 1e-9);
    assert_eq!(l[0].project.as_deref(), Some("project-a"));
    assert_eq!((l[0].from, l[0].to), (T0, T0 + 30 * S));
}

#[test]
fn same_tool_on_the_same_file_five_times_is_a_loop_too() {
    let mut db = testutil::db_with(&[], "UTC");
    let calls: Vec<ToolCall> = (0..5)
        .map(|i| {
            call(
                &format!("e{i}"),
                "k",
                "s9",
                T0 + i * S,
                "Edit",
                &format!("h{i}"),
                Some("/home/demo/a.rs"),
            )
        })
        .collect();
    let tx = db.transaction().unwrap();
    store(
        &tx,
        &Activity {
            calls: calls.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    tx.commit().unwrap();
    let b = Bucketer::from_name("UTC");
    let l = loops(&db.conn, &Filters::default(), CostMode::Reported, &b, 10).unwrap();
    assert_eq!(l.len(), 1);
    assert!(!l[0].identical);
    assert_eq!(l[0].file_path.as_deref(), Some("/home/demo/a.rs"));
    // Four are not enough.
    let tx = db.transaction().unwrap();
    tx.execute("DELETE FROM tool_call WHERE call_id = 'e4'", [])
        .unwrap();
    tx.commit().unwrap();
    assert!(
        loops(&db.conn, &Filters::default(), CostMode::Reported, &b, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn files_read_again_and_again() {
    let db = fixture();
    let b = Bucketer::from_name("UTC");
    let prices = crate::pricing::PriceBook::load_default();
    let h = heavy_files(&db.conn, &Filters::default(), &b, &prices, 10).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].path, "/home/demo/project-a/src/main.rs");
    assert_eq!(h[0].reads, 5);
    assert_eq!(h[0].sessions, 2);
    assert_eq!(h[0].tokens, 2000);
    assert!(h[0].cost > 0.0);
    // A date range that ends before the reads: nothing.
    let f = Filters {
        to_day: Some(b.bucket(T0).0 - 1),
        ..Default::default()
    };
    assert!(heavy_files(&db.conn, &f, &b, &prices, 10)
        .unwrap()
        .is_empty());
}

#[test]
fn error_share_by_tool_and_day() {
    let db = fixture();
    let b = Bucketer::from_name("UTC");
    let e = errors(&db.conn, &Filters::default(), &b).unwrap();
    assert_eq!(e.tools.len(), 1);
    assert_eq!(e.tools[0].requests, 7);
    assert_eq!(e.tools[0].errors, 2);
    assert!((e.share - 2.0 / 9.0).abs() < 1e-9);
    assert_eq!(e.days.len(), 1);
    assert_eq!((e.days[0].overloaded, e.days[0].rate_limit), (1, 1));
}

#[test]
fn response_time_and_tokens_per_second() {
    let db = fixture();
    let s = speed(&db.conn, &Filters::default()).unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].requests, 3);
    assert_eq!(s[0].median_first_ms, 1000);
    assert_eq!(s[0].median_total_ms, 5000);
    // 410 output tokens over 15 s.
    assert!((s[0].tokens_per_sec.unwrap() - 410.0 / 15.0).abs() < 1e-9);
}

#[test]
fn a_session_priced_on_other_models() {
    let db = fixture();
    let prices = crate::pricing::PriceBook::load_default();
    let w = session_what_if(&db.conn, "claude_code", "s1", &prices).unwrap();
    assert_eq!(w.models, ["claude-sonnet-4-5"]);
    assert!(w.alternatives.len() > 10);
    assert!(w.alternatives.windows(2).all(|p| p[0].cost <= p[1].cost));
    assert!(w
        .alternatives
        .iter()
        .any(|a| a.model.starts_with("claude-opus")));
    let none = session_what_if(&db.conn, "claude_code", "missing", &prices).unwrap();
    assert_eq!(none.actual, 0.0);
    assert!(none.alternatives.iter().all(|a| a.cost == 0.0));
}

#[test]
fn cost_per_added_line_through_the_git_link() {
    let db = fixture();
    db.conn
        .execute_batch(
            "INSERT INTO git_repo(id, root) VALUES (1, '/home/demo/project-a');
             INSERT INTO git_commit(repo_id, hash, ts, added, deleted) VALUES (1, 'abc', 0, 95, 3);
             INSERT INTO session_commit(source, session_id, repo_id, hash, confidence, weight, share)
                 VALUES ('claude_code', 's1', 1, 'abc', 'high', 1.0, 1.0);",
        )
        .unwrap();
    let l = line_cost(&db.conn, &Filters::default(), CostMode::Reported).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].model, "claude-sonnet-4-5");
    assert!((l[0].cost - 9.0).abs() < 1e-9, "{l:?}");
    assert!((l[0].lines - 95.0).abs() < 1e-9);
    assert!((l[0].per_line.unwrap() - 9.0 / 95.0).abs() < 1e-9);
}

#[test]
fn errors_are_classified_from_their_bytes() {
    assert_eq!(
        error_kind(b"Claude AI usage limit reached|1736503200"),
        "limit"
    );
    assert_eq!(error_kind(br#"{"status":429}"#), "rate_limit");
    assert_eq!(error_kind(b"overloaded_error"), "overloaded");
    assert_eq!(error_kind(b"Internal server error"), "api_error");
    assert_eq!(tokens_of_len(0), 0);
    assert_eq!(tokens_of_len(400), 100);
}
