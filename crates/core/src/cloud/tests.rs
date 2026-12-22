use super::*;
use serde_json::json;

const DAY: i64 = 86_400_000;

fn utc() -> Bucketer {
    Bucketer::from_name("UTC")
}

fn session_json() -> Value {
    // Shaped like a real session object; every value is made up.
    json!({
        "id": "session_demo1",
        "title": "never read",
        "created_at": "2026-03-01T10:00:00Z",
        "updated_at": "2026-03-03T18:30:00.123Z",
        "session_status": "idle",
        "session_context": {
            "model": "claude-opus-4-6",
            "sources": [{"type": "git_repository", "git_repository": {"url": "https://github.com/demo/app.git"}}]
        },
        "external_metadata": {
            "usage": {
                "input_tokens": 3000,
                "output_tokens": 301,
                "cache_read_tokens": 90000,
                "cache_write_tokens": 600,
                "cost_usd": 3.0
            }
        }
    })
}

#[test]
fn parses_a_session_object() {
    let s = parse_session(&session_json()).unwrap();
    assert_eq!(s.id, "session_demo1");
    assert_eq!(s.model, "claude-opus-4-6");
    assert_eq!(s.repo.as_deref(), Some("github.com/demo/app"));
    assert_eq!(s.tokens.input, 3000);
    assert_eq!(s.tokens.output, 301);
    assert_eq!(s.tokens.cache_read, 90000);
    assert_eq!(s.tokens.cache_write_5m, 600);
    assert_eq!(s.cost, 3.0);
    assert!(s.updated_ms > s.created_ms);
}

#[test]
fn sessions_without_usage_or_dates_are_skipped() {
    let mut v = session_json();
    v["external_metadata"] = json!({});
    assert!(parse_session(&v).is_none());
    let mut v = session_json();
    v["created_at"] = json!(null);
    assert!(parse_session(&v).is_none());
    let list = json!({"data": [session_json(), {"id": "x"}], "has_more": false});
    assert_eq!(parse_list(&list).len(), 1);
    assert_eq!(parse_list(&json!([session_json()])).len(), 1);
    assert!(parse_list(&json!({"error": "nope"})).is_empty());
}

#[test]
fn repository_urls_are_normalised() {
    assert_eq!(
        repo_of("https://github.com/A/b").as_deref(),
        Some("github.com/A/b")
    );
    assert_eq!(
        repo_of("git@example.com:A/b.git").as_deref(),
        Some("example.com/A/b")
    );
    assert_eq!(
        repo_of("https://x-token@example.com/A/b/").as_deref(),
        Some("example.com/A/b")
    );
    assert_eq!(repo_of("not a url"), None);
}

fn sum(events: &[UsageEvent]) -> (Tokens, f64) {
    let mut t = Tokens::default();
    let mut c = 0.0;
    for e in events {
        t = add(&t, &e.tokens);
        c += e.cost_reported.unwrap_or(0.0);
    }
    (t, c)
}

fn as_stored(events: &[UsageEvent], b: &Bucketer) -> HashMap<String, HashMap<i64, DayRow>> {
    let mut out: HashMap<String, HashMap<i64, DayRow>> = HashMap::new();
    for e in events {
        out.entry(e.session_id.clone().unwrap())
            .or_default()
            .insert(
                b.bucket(e.ts).0,
                DayRow {
                    tokens: e.tokens,
                    cost: e.cost_reported.unwrap_or(0.0),
                },
            );
    }
    out
}

#[test]
fn a_new_session_is_spread_over_its_days() {
    let b = utc();
    let s = parse_session(&session_json()).unwrap();
    let ev = plan(std::slice::from_ref(&s), &HashMap::new(), &b);
    assert_eq!(ev.len(), 3);
    let (t, c) = sum(&ev);
    assert_eq!(t, s.tokens);
    assert!((c - 3.0).abs() < 1e-9);
    let first = b.bucket(s.created_ms).0;
    for (k, e) in ev.iter().enumerate() {
        let day = first + k as i64;
        assert_eq!(b.bucket(e.ts).0, day, "row {k} lands on its own day");
        assert_eq!(e.dedup_key, format!("cloud:session_demo1:{day}"));
        assert_eq!(e.source, "claude_code");
        assert!(e.replace);
        assert!(e.ts >= s.created_ms && e.ts <= s.updated_ms);
    }
    assert_eq!(ev[0].tokens.output, 100);
    assert_eq!(ev[2].tokens.output, 101);
}

#[test]
fn growth_goes_to_the_last_active_day_and_no_change_writes_nothing() {
    let b = utc();
    let s = parse_session(&session_json()).unwrap();
    let ev = plan(std::slice::from_ref(&s), &HashMap::new(), &b);
    let stored = as_stored(&ev, &b);
    assert!(plan(std::slice::from_ref(&s), &stored, &b).is_empty());

    let mut later = s.clone();
    later.updated_ms += 2 * DAY;
    later.tokens.output += 50;
    later.cost += 1.5;
    let ev2 = plan(std::slice::from_ref(&later), &stored, &b);
    assert_eq!(ev2.len(), 1);
    assert_eq!(b.bucket(ev2[0].ts).0, b.bucket(later.updated_ms).0);
    assert_eq!(ev2[0].tokens.output, 50);
    assert!((ev2[0].cost_reported.unwrap() - 1.5).abs() < 1e-9);

    // Growth on a day that already has a row adds to it.
    let mut stored2 = stored.clone();
    for (sid, days) in as_stored(&ev2, &b) {
        stored2.entry(sid).or_default().extend(days);
    }
    let mut again = later.clone();
    again.tokens.input += 7;
    let ev3 = plan(std::slice::from_ref(&again), &stored2, &b);
    assert_eq!(ev3.len(), 1);
    assert_eq!(ev3[0].tokens.output, 50);
    assert_eq!(ev3[0].tokens.input, 7);
}

#[test]
fn a_long_session_is_spread_over_at_most_sixty_days() {
    let b = utc();
    let mut s = parse_session(&session_json()).unwrap();
    s.updated_ms = s.created_ms + 200 * DAY;
    let ev = plan(std::slice::from_ref(&s), &HashMap::new(), &b);
    assert_eq!(ev.len(), MAX_SPREAD_DAYS as usize);
    assert_eq!(sum(&ev).0, s.tokens);
}

#[test]
fn stored_rows_are_read_back() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE usage_event(source TEXT, dedup_key TEXT, session_id TEXT, day INTEGER,
            input INTEGER, output INTEGER, cache_read INTEGER, cache_write_5m INTEGER, cost_reported REAL);
         INSERT INTO usage_event VALUES('claude_code','cloud:s1:10','s1',10,1,2,3,4,0.5);
         INSERT INTO usage_event VALUES('claude_code','abc','s2',10,1,2,3,4,0.5);",
    )
    .unwrap();
    let got = stored(&conn).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got["s1"][&10].tokens.cache_write_5m, 4);
    assert_eq!(got["s1"][&10].cost, 0.5);
}

#[test]
fn codex_task_pages_are_read_leniently() {
    let page = json!({
        "items": [
            {"id": "task_e_1", "title": "never read", "created_at": 1767268800.5,
             "updated_at": 1767269800.0,
             "task_status_display": {"latest_turn_status_display": {"turn_status": "completed"}}},
            {"id": "task_e_2", "created_at": "2026-01-02T00:00:00Z", "status": "Failed"},
            {"id": "task_e_3", "status": "pending"},
            {"title": "no id", "created_at": 1767268800}
        ],
        "cursor": "abc"
    });
    let (tasks, cursor) = parse_codex_tasks(&page);
    assert_eq!(cursor.as_deref(), Some("abc"));
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].created_ms, 1_767_268_800_500);
    assert_eq!(tasks[0].status.as_deref(), Some("completed"));
    assert_eq!(tasks[1].status.as_deref(), Some("failed"));
    let (none, c) = parse_codex_tasks(&json!({"detail": "Unauthorized"}));
    assert!(none.is_empty() && c.is_none());
    let mut odd = page.clone();
    odd["items"][0]["status"] = json!("a free-text sentence that is not a status");
    odd["items"][0]["task_status_display"] = json!(null);
    assert_eq!(parse_codex_tasks(&odd).0[0].status, None);
}

#[test]
fn codex_tasks_are_stored_once_and_counted_by_period() {
    let conn = Connection::open_in_memory().unwrap();
    crate::db::schema::migrate(&conn).unwrap();
    let b = utc();
    let now = 1_767_268_800_000 + 40 * DAY;
    let task = |id: &str, age_days: i64, status: Option<&str>| CloudTask {
        id: id.into(),
        created_ms: now - age_days * DAY,
        updated_ms: None,
        status: status.map(str::to_string),
    };
    let tasks = vec![
        task("a", 0, Some("completed")),
        task("b", 3, Some("failed")),
        task("c", 20, None),
        task("d", 35, None),
    ];
    assert_eq!(store_tasks(&conn, CODEX_TASKS, &tasks).unwrap(), 4);
    assert_eq!(store_tasks(&conn, CODEX_TASKS, &tasks[..2]).unwrap(), 0);
    let c = task_counts(&conn, CODEX_TASKS, now, &b).unwrap();
    assert_eq!(
        c,
        TaskCounts {
            total: 4,
            last7: 2,
            last30: 3,
            failed: 1
        }
    );
}

/// A row of the current list (`/v1/code/sessions`); every value is made up.
fn code_session_json() -> Value {
    json!({
        "id": "cse_demo1",
        "status": "active",
        "environment_kind": "anthropic_cloud",
        "config": { "model": "claude-opus-5-6", "origin": "web" },
        "created_at": "2026-03-01T10:00:00Z",
        "last_event_at": "2026-03-01T11:00:00Z",
        "external_metadata": {
            "model": "claude-other",
            "current_branches": { "demo/app": "main" },
            "usage": { "input_tokens": 2466, "output_tokens": "145", "cache_read_tokens": 9, "cache_write_tokens": 0 }
        }
    })
}

#[test]
fn parses_a_row_of_the_current_list() {
    let s = parse_session(&code_session_json()).unwrap();
    // The same id as in the older list, so nothing is counted twice.
    assert_eq!(s.id, "session_demo1");
    assert_eq!(s.model, "claude-opus-5-6");
    assert_eq!(s.repo.as_deref(), Some("github.com/demo/app"));
    assert_eq!((s.tokens.input, s.tokens.output), (2466, 145));
    assert_eq!(s.updated_ms - s.created_ms, 3_600_000);
    // No cost reported: left to the price list.
    let rows = plan(&[s], &HashMap::new(), &utc());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].cost_reported, None);
}

#[test]
fn remote_control_sessions_are_left_out() {
    let mut v = code_session_json();
    v["environment_kind"] = json!("bridge");
    assert!(is_remote_control(&v) && has_usage(&v));
    assert!(parse_session(&v).is_none());
}
