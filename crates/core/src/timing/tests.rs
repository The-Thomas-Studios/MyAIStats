use super::*;
use crate::agents::store;
use crate::model::{Activity, Mark, Timing, ToolCall, UsageEvent};
use crate::testutil;

const T0: i64 = 1_797_000_000_000; // 2026-12-11T14:40:00Z
/// 2026-12-14T00:00:00Z, a Monday.
const MONDAY: i64 = 1_797_206_400_000;
const S: i64 = 1000;

#[test]
fn turns_split_ai_time_from_your_replies() {
    let t = Timeline {
        prompts: vec![T0, T0 + 300 * S, T0 + 3 * HOUR],
        // Turn 1: responses at +30 s and +90 s. Turn 2: +320 s. Turn 3: +3 h 10 s.
        responses: vec![
            T0 + 30 * S,
            T0 + 90 * S,
            T0 + 320 * S,
            T0 + 3 * HOUR + 10 * S,
        ],
        permissions: vec![(T0 + 60 * S, 20 * S)],
    };
    let turns = turns(&t);
    assert_eq!(turns.len(), 3);
    // 90 s of turn 1, of which 20 s waited on a permission prompt.
    assert_eq!(turns[0].ai_ms, 70 * S);
    assert_eq!(turns[0].permission_ms, 20 * S);
    // You replied 210 s after the last response.
    assert_eq!(turns[0].reply_ms, Some(210 * S));
    // Over two hours until the next prompt: a pause, left out.
    assert_eq!(turns[1].ai_ms, 20 * S);
    assert_eq!(turns[1].reply_ms, None);
    assert_eq!(turns[1].pauses, 1);
    // The last turn has no reply.
    assert_eq!(turns[2].ai_ms, 10 * S);
    assert_eq!(turns[2].reply_ms, None);
    assert_eq!(turns[2].pauses, 0);
}

#[test]
fn long_gaps_inside_a_turn_are_left_out() {
    let t = Timeline {
        prompts: vec![T0],
        responses: vec![T0 + 60 * S, T0 + 60 * S + 2 * HOUR, T0 + 70 * S + 2 * HOUR],
        permissions: vec![],
    };
    let turns = turns(&t);
    assert_eq!(turns[0].ai_ms, 70 * S);
    assert_eq!(turns[0].pauses, 1);
}

#[test]
fn a_prompt_without_an_answer_is_not_a_turn() {
    let t = Timeline {
        prompts: vec![T0, T0 + 10 * S],
        responses: vec![T0 + 40 * S],
        permissions: vec![],
    };
    let turns = turns(&t);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].start, T0 + 10 * S);
}

#[test]
fn slow_days_need_a_clear_difference() {
    // First token 1.5× later and at least a second later.
    assert!(is_slow(3_000, None, 2_000, None));
    assert!(!is_slow(2_900, None, 2_000, None));
    assert!(!is_slow(900, None, 600, None));
    // Or 1.5× fewer tokens per second.
    assert!(is_slow(2_000, Some(40.0), 2_000, Some(60.0)));
    assert!(!is_slow(2_000, Some(41.0), 2_000, Some(60.0)));
}

#[test]
fn start_score_weighs_room_most() {
    assert_eq!(start_score(1.0, None, None), 100.0);
    assert_eq!(start_score(0.0, None, None), 40.0);
    // Half as fast and 5 overloads per 100 requests.
    assert_eq!(start_score(1.0, Some(0.5), Some(5.0)), 80.0);
}

fn ev(key: &str, session: &str, ts: i64, source: &str) -> UsageEvent {
    let mut e = UsageEvent::new(source, key, "claude-sonnet-4-5", ts);
    e.session_id = Some(session.into());
    e.project_path = Some("/home/demo/project-a".into());
    e.tokens.output = 100;
    e.cost_reported = Some(1.0);
    e
}

fn prompt(session: &str, ts: i64) -> Mark {
    Mark {
        source: "claude_code".into(),
        session_id: session.into(),
        ts,
        kind: "prompt".into(),
        ..Default::default()
    }
}

#[test]
fn waiting_sums_by_day_and_project_and_names_silent_tools() {
    let events = vec![
        ev("a1", "s1", T0 + 30 * S, "claude_code"),
        ev("a2", "s1", T0 + 60 * S, "claude_code"),
        ev("a3", "s1", T0 + 200 * S, "claude_code"),
        ev("g1", "g", T0, "gemini"),
    ];
    let mut db = testutil::db_with(&events, "UTC");
    let a = Activity {
        calls: vec![ToolCall {
            source: "claude_code".into(),
            call_id: "c1".into(),
            session_id: Some("s1".into()),
            event_key: Some("a1".into()),
            ts: T0 + 30 * S,
            name: "Bash".into(),
            kind: "command".into(),
            file_path: None,
            input_hash: None,
        }],
        marks: vec![
            prompt("s1", T0),
            prompt("s1", T0 + 180 * S),
            Mark {
                kind: "permission".into(),
                name: "allow".into(),
                detail: Some("c1".into()),
                value2: 1,
                ..prompt("s1", T0 + 45 * S)
            },
        ],
        ..Default::default()
    };
    let tx = db.transaction().unwrap();
    store(&tx, &a).unwrap();
    tx.commit().unwrap();
    let w = waiting(&db.conn, &Filters::default(), &Bucketer::from_name("UTC")).unwrap();
    // Turn 1: 60 s, 15 s of it on the permission prompt; you replied after 120 s.
    // Turn 2: 20 s.
    assert_eq!(w.turns, 2);
    assert_eq!(w.ai_ms, 45 * S + 20 * S);
    assert_eq!(w.permission_ms, 15 * S);
    assert_eq!(w.user_ms, 120 * S + 15 * S);
    assert_eq!(w.days.len(), 1);
    assert_eq!(w.projects[0].project, "project-a");
    assert_eq!(w.projects[0].turns, 2);
    assert_eq!(w.silent, ["gemini"]);
}

#[test]
fn speed_days_mark_the_slow_day() {
    let mut events = Vec::new();
    let mut timings = Vec::new();
    // Ten days of 2 s first tokens, then one day of 6 s.
    for d in 0..11 {
        for i in 0..4 {
            let key = format!("e{d}-{i}");
            events.push(ev(&key, "s", T0 + d * DAY + i * 60 * S, "claude_code"));
            let first = if d == 10 { 6_000 } else { 2_000 };
            timings.push(Timing {
                event_key: key,
                first_ms: first,
                last_ms: first + 2_000,
            });
        }
    }
    let mut db = testutil::db_with(&events, "UTC");
    let tx = db.transaction().unwrap();
    store(
        &tx,
        &Activity {
            timings,
            ..Default::default()
        },
    )
    .unwrap();
    tx.commit().unwrap();
    let s = speed_days(&db.conn, &Filters::default(), &Bucketer::from_name("UTC")).unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].median_first_ms, 2_000);
    assert_eq!(s[0].days.len(), 11);
    let slow: Vec<bool> = s[0].days.iter().map(|d| d.slow).collect();
    assert_eq!(slow.iter().filter(|x| **x).count(), 1);
    assert!(slow[10]);
}

#[test]
fn best_start_prefers_a_fresh_window_in_your_usual_hours() {
    // Four weeks: every Monday you work 09:00-13:00 UTC (heavy), and Tuesdays 09:00 (light).
    let monday = MONDAY;
    let mut events = Vec::new();
    for w in 1..5 {
        let day = monday - w * 7 * DAY;
        for h in 9..13 {
            let mut e = ev(&format!("m{w}-{h}"), "s", day + h * HOUR, "claude_code");
            e.cost_reported = Some(10.0);
            events.push(e);
        }
        let mut e = ev(&format!("t{w}"), "t", day + DAY + 9 * HOUR, "claude_code");
        e.cost_reported = Some(0.1);
        events.push(e);
    }
    let db = testutil::db_with(&events, "UTC");
    let r = best_start(
        &db.conn,
        &Filters::default(),
        &Bucketer::from_name("UTC"),
        monday,
    )
    .unwrap();
    assert!(r.weeks > 3.0);
    // Monday 12:00: three heavy hours before → little room. Monday 09:00: fresh.
    assert!(r.cells[0][12].room < 0.5, "{:?}", r.cells[0][12]);
    assert_eq!(r.cells[0][9].room, 1.0);
    assert!(r.cells[0][9].usual > 0.9);
    // Picks come from the hours you work, best first.
    let first = &r.picks[0];
    assert!(first.score >= r.picks.last().unwrap().score);
    assert!(r
        .picks
        .iter()
        .all(|p| r.cells[p.dow as usize][p.hour as usize].usual > 0.0));
    assert!(first.reasons.contains(&"fresh".to_string()));
}
