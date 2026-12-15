use super::*;
use crate::model::{Tokens, UsageEvent};
use crate::testutil;

const DAY: i64 = 86_400_000;
const D0: i64 = 20_000; // 2024-10-04, a Friday

fn ev(
    day: i64,
    hour: i64,
    n: i64,
    tokens: i64,
    session: &str,
    source: &str,
    model: &str,
) -> UsageEvent {
    let ts = day * DAY + hour * 3_600_000 + n * 1000;
    let mut e = UsageEvent::new(source, format!("{session}-{day}-{hour}-{n}"), model, ts);
    e.session_id = Some(session.into());
    e.project_path = Some(format!("/home/demo/project-{}", day % 3));
    e.tokens = Tokens {
        input: tokens,
        ..Default::default()
    };
    e
}

fn get<'a>(all: &'a [Achievement], id: &str) -> &'a Achievement {
    all.iter().find(|a| a.id == id).unwrap()
}

fn utc() -> Bucketer {
    Bucketer::from_name("UTC")
}

#[test]
fn definitions_are_unique_and_at_least_twenty() {
    assert!(DEFS.len() >= 20);
    assert_eq!(ids().len(), DEFS.len());
}

#[test]
fn cumulative_thresholds_unlock_on_the_crossing_day() {
    // 400k tokens a day for 30 days: 1M is crossed on day 3, 10M on day 25.
    let events: Vec<_> = (0..30)
        .map(|i| {
            ev(
                D0 + i,
                12,
                0,
                400_000,
                &format!("s{i}"),
                "claude_code",
                "claude-sonnet-4-5",
            )
        })
        .collect();
    let db = testutil::db_with(&events, "UTC");
    let all = compute(&db.conn, &AppSettings::default(), &utc()).unwrap();
    assert_eq!(get(&all, "tokens_1m").unlocked_at, Some((D0 + 2) * DAY));
    assert_eq!(get(&all, "tokens_10m").unlocked_at, Some((D0 + 24) * DAY));
    assert_eq!(get(&all, "tokens_100m").unlocked_at, None);
    assert!((get(&all, "tokens_100m").progress - 0.12).abs() < 1e-9);
    // 30 days in a row.
    assert_eq!(get(&all, "streak_7").unlocked_at, Some((D0 + 6) * DAY));
    assert_eq!(get(&all, "streak_30").unlocked_at, Some((D0 + 29) * DAY));
    assert!((get(&all, "streak_100").progress - 0.3).abs() < 1e-9);
    // Sessions: the first one unlocks at its start.
    assert_eq!(
        get(&all, "first_session").unlocked_at,
        Some(D0 * DAY + 12 * 3_600_000)
    );
    assert!((get(&all, "sessions_100").progress - 0.3).abs() < 1e-9);
    // 30 days from a Friday hold 9 weekend days: counted, not yet 20.
    let wk = get(&all, "weekend_warrior");
    assert!(wk.unlocked_at.is_none());
    assert_eq!(wk.value, 9.0);
}

#[test]
fn habits_night_early_comeback_and_variety() {
    let mut events = Vec::new();
    // Ten nights where most tokens are between 00:00 and 05:00.
    for i in 0..10 {
        events.push(ev(D0 + i, 2, 0, 900, &format!("n{i}"), "codex", "gpt-5"));
        events.push(ev(D0 + i, 14, 0, 100, &format!("n{i}"), "codex", "gpt-5"));
    }
    // Ten early starts at 06:00 after a 40-day break (comeback).
    for i in 0..10 {
        events.push(ev(
            D0 + 50 + i,
            6,
            0,
            100,
            &format!("e{i}"),
            "claude_code",
            "claude-sonnet-4-5",
        ));
    }
    // Five tools.
    for (k, tool) in ["gemini_cli", "cursor", "opencode"].iter().enumerate() {
        events.push(ev(D0 + 70, 10, k as i64, 10, "t", tool, "gemini-2.5-pro"));
    }
    let db = testutil::db_with(&events, "UTC");
    let all = compute(&db.conn, &AppSettings::default(), &utc()).unwrap();
    assert_eq!(get(&all, "night_coder").unlocked_at, Some((D0 + 9) * DAY));
    assert_eq!(get(&all, "early_bird").unlocked_at, Some((D0 + 59) * DAY));
    assert_eq!(get(&all, "comeback").unlocked_at, Some((D0 + 50) * DAY));
    assert_eq!(get(&all, "polyglot").unlocked_at, Some((D0 + 70) * DAY));
    assert_eq!(get(&all, "model_collector").value, 3.0);
    assert_eq!(get(&all, "explorer").value, 3.0);
}

#[test]
fn spend_and_subscription_crusher() {
    let events: Vec<_> = (0..3)
        .map(|i| ev(D0 + i, 12, 0, 1000, "s", "claude_code", "claude-sonnet-4-5"))
        .collect();
    let mut db = testutil::db_with(&events, "UTC");
    // Prices are not part of this test: set API-equivalent cost directly.
    db.conn
        .execute("UPDATE daily_rollup SET cost_api = 60", [])
        .unwrap();
    db.conn
        .execute(
            "INSERT INTO subscription(tool, plan, monthly_price, currency, start_date) VALUES('claude_code', 'pro', 18, 'USD', '2024-01-01')",
            [],
        )
        .unwrap();
    let all = compute(&db.conn, &AppSettings::default(), &utc()).unwrap();
    assert_eq!(get(&all, "cost_100").unlocked_at, Some((D0 + 1) * DAY));
    assert!(get(&all, "big_day").unlocked_at.is_none());
    assert!((get(&all, "big_day").progress - 0.6).abs() < 1e-9);
    // 180 / 18 = 10x in October 2024; unlocked at the end of the month.
    let crush = get(&all, "subscription_crusher");
    assert!((crush.value - 10.0).abs() < 1e-9);
    assert_eq!(
        crush.unlocked_at,
        Some(day_number(NaiveDate::from_ymd_opt(2024, 10, 31).unwrap()) * DAY)
    );
    // A subscription in an unknown currency is never converted by guess.
    db.conn
        .execute("UPDATE subscription SET currency = 'XYZ'", [])
        .unwrap();
    let all = compute(&db.conn, &AppSettings::default(), &utc()).unwrap();
    assert_eq!(get(&all, "subscription_crusher").value, 0.0);
    let _ = &mut db;
}

#[test]
fn marathon_and_cache_master() {
    let mut events = Vec::new();
    for h in 0..6 {
        events.push(ev(
            D0,
            8 + h,
            0,
            1000,
            "long",
            "claude_code",
            "claude-opus-4-1",
        ));
    }
    let mut cached = ev(D0 + 1, 9, 0, 100_000, "c", "claude_code", "claude-opus-4-1");
    cached.tokens.cache_read = 900_000;
    events.push(cached);
    let db = testutil::db_with(&events, "UTC");
    let all = compute(&db.conn, &AppSettings::default(), &utc()).unwrap();
    assert_eq!(
        get(&all, "marathon").unlocked_at,
        Some(D0 * DAY + 13 * 3_600_000)
    );
    // 900k of 1.106M prompt tokens = 81% after day 2.
    assert_eq!(get(&all, "cache_master").unlocked_at, Some((D0 + 1) * DAY));
}

#[test]
fn sync_is_idempotent_and_badges_never_lock_again() {
    let events: Vec<_> = (0..7)
        .map(|i| {
            ev(
                D0 + i,
                12,
                0,
                200_000,
                "s",
                "claude_code",
                "claude-sonnet-4-5",
            )
        })
        .collect();
    let mut db = testutil::db_with(&events, "UTC");
    let s = AppSettings::default();
    let tx = db.transaction().unwrap();
    let new = sync(&tx, &s, &utc()).unwrap();
    tx.commit().unwrap();
    assert!(new.contains(&"streak_7".to_string()) && new.contains(&"tokens_1m".to_string()));
    let tx = db.transaction().unwrap();
    assert!(sync(&tx, &s, &utc()).unwrap().is_empty());
    tx.commit().unwrap();
    // The data goes away; the badge stays.
    db.conn
        .execute_batch("DELETE FROM daily_rollup; DELETE FROM session;")
        .unwrap();
    let all = list(&db.conn, &s, &utc()).unwrap();
    assert_eq!(get(&all, "streak_7").unlocked_at, Some((D0 + 6) * DAY));
    let week = unlocked_between(&db.conn, (D0 + 6) * DAY, (D0 + 7) * DAY).unwrap();
    assert!(week.iter().any(|(id, _)| id == "streak_7"));
    assert_eq!(
        unlocked_at(&db.conn, "streak_7").unwrap(),
        Some((D0 + 6) * DAY)
    );
}
