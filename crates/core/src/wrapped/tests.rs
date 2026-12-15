use super::*;
use crate::model::{Tokens, UsageEvent};
use crate::testutil;

const DAY: i64 = 86_400_000;

fn day(y: i32, m: u32, d: u32) -> i64 {
    day_number(NaiveDate::from_ymd_opt(y, m, d).unwrap())
}

fn ev(
    d: i64,
    hour: i64,
    tokens: i64,
    session: &str,
    source: &str,
    model: &str,
    project: &str,
) -> UsageEvent {
    let ts = d * DAY + hour * 3_600_000;
    let mut e = UsageEvent::new(source, format!("{session}-{d}-{hour}-{tokens}"), model, ts);
    e.session_id = Some(session.into());
    e.project_path = Some(format!("/home/demo/{project}"));
    e.tokens = Tokens {
        input: tokens,
        output: tokens / 10,
        ..Default::default()
    };
    e
}

fn utc() -> Bucketer {
    Bucketer::from_name("UTC")
}

#[test]
fn bounds_cover_months_and_years() {
    assert_eq!(
        bounds(2025, Some(2)).unwrap(),
        (day(2025, 2, 1), day(2025, 2, 28))
    );
    assert_eq!(
        bounds(2024, Some(12)).unwrap(),
        (day(2024, 12, 1), day(2024, 12, 31))
    );
    assert_eq!(
        bounds(2024, None).unwrap(),
        (day(2024, 1, 1), day(2024, 12, 31))
    );
    assert!(bounds(2024, Some(13)).is_err());
}

#[test]
fn month_summary_has_exact_numbers() {
    let mut events = Vec::new();
    // March 2025: Claude Code with Sonnet for the first half, Codex with GPT-5 later on.
    for d in 1..=10 {
        events.push(ev(
            day(2025, 3, d),
            10,
            1000,
            &format!("a{d}"),
            "claude_code",
            "claude-sonnet-4-5",
            "project-a",
        ));
    }
    for d in 20..=24 {
        events.push(ev(
            day(2025, 3, d),
            23,
            3000,
            &format!("b{d}"),
            "codex",
            "gpt-5",
            "project-b",
        ));
    }
    // One long session on the 5th with a second request two hours later.
    events.push(ev(
        day(2025, 3, 5),
        12,
        5000,
        "a5",
        "claude_code",
        "claude-sonnet-4-5",
        "project-a",
    ));
    // Outside the month: February and April.
    events.push(ev(
        day(2025, 2, 27),
        10,
        700,
        "feb",
        "claude_code",
        "claude-sonnet-4-5",
        "project-a",
    ));
    events.push(ev(
        day(2025, 4, 1),
        10,
        9999,
        "apr",
        "codex",
        "gpt-5",
        "project-b",
    ));
    let db = testutil::db_with(&events, "UTC");
    let w = build(
        &db.conn,
        &AppSettings::default(),
        &utc(),
        day(2025, 12, 1),
        2025,
        Some(3),
    )
    .unwrap();

    // input 10×1000 + 5×3000 + 5000 = 30000; output a tenth of that.
    assert_eq!(w.input, 30_000);
    assert_eq!(w.output, 3_000);
    assert_eq!(w.tokens, 33_000);
    assert_eq!(w.events, 16);
    assert_eq!(w.sessions, 15);
    assert_eq!(w.active_days, 15);
    assert_eq!(w.longest_streak, 10);
    assert_eq!(w.streak_from, Some(day(2025, 3, 1)));
    assert_eq!(w.streak_to, Some(day(2025, 3, 10)));
    assert_eq!(w.series.len(), 31);
    assert_eq!(w.series[4], 6_600);
    assert_eq!(w.series.iter().sum::<i64>(), w.tokens);
    assert_eq!(w.hours[10], 11_000);
    assert_eq!(w.hours[12], 5_500);
    assert_eq!(w.hours[23], 16_500);
    assert_eq!(w.weekdays.iter().sum::<i64>(), w.tokens);
    assert_eq!(w.prev_tokens, 770);

    // A tie (16 500 each) is broken by id.
    assert_eq!(w.tools[0].id, "claude_code");
    assert_eq!(w.tools[1].id, "codex");
    assert_eq!(w.tools[0].tokens, 16_500);
    assert!((w.tools[0].share - 0.5).abs() < 1e-9);
    assert_eq!(w.projects.len(), 2);
    let busiest = w.busiest_day.unwrap();
    assert_eq!(busiest.day, day(2025, 3, 5));
    assert_eq!(busiest.tokens, 6_600);
    let big = w.biggest_session.unwrap();
    assert_eq!(big.tokens, 6_600);
    assert_eq!(big.project_name.as_deref(), Some("project-a"));

    let shift = w.shift.unwrap();
    assert_eq!(shift.from, "claude-sonnet-4-5");
    assert_eq!(shift.to, "gpt-5");
    assert_eq!(shift.to_share_before, 0.0);
    assert_eq!(shift.to_share_after, 1.0);
    assert!(w.paid.is_none());
}

#[test]
fn year_series_is_monthly_and_paid_counts_started_months() {
    let events = vec![
        ev(
            day(2025, 1, 15),
            9,
            100,
            "s1",
            "claude_code",
            "claude-sonnet-4-5",
            "project-a",
        ),
        ev(
            day(2025, 6, 15),
            9,
            200,
            "s2",
            "claude_code",
            "claude-sonnet-4-5",
            "project-a",
        ),
    ];
    let db = testutil::db_with(&events, "UTC");
    db.conn
        .execute(
            "INSERT INTO subscription (tool, plan, monthly_price, currency, start_date, end_date)
             VALUES ('claude_code', 'Pro', 20, 'USD', '2025-03-10', NULL)",
            [],
        )
        .unwrap();
    // Today is 2025-07-02: March to July are paid months.
    let w = build(
        &db.conn,
        &AppSettings::default(),
        &utc(),
        day(2025, 7, 2),
        2025,
        None,
    )
    .unwrap();
    assert_eq!(w.series.len(), 12);
    assert_eq!(w.series[0], 110);
    assert_eq!(w.series[5], 220);
    assert_eq!(w.paid, Some(100.0));
    assert!(w.shift.is_none());
    assert_eq!(w.longest_streak, 1);
}

#[test]
fn achievements_of_the_period_are_listed() {
    let events: Vec<_> = (0..8)
        .map(|i| {
            ev(
                day(2025, 5, 1) + i,
                9,
                200_000,
                &format!("s{i}"),
                "claude_code",
                "claude-sonnet-4-5",
                "project-a",
            )
        })
        .collect();
    let db = testutil::db_with(&events, "UTC");
    let s = AppSettings::default();
    let may = build(&db.conn, &s, &utc(), day(2025, 6, 1), 2025, Some(5)).unwrap();
    let ids: Vec<&str> = may.achievements.iter().map(|a| a.id.as_str()).collect();
    assert!(ids.contains(&"first_session"));
    assert!(ids.contains(&"tokens_1m"));
    assert!(ids.contains(&"streak_7"));
    let june = build(&db.conn, &s, &utc(), day(2025, 7, 1), 2025, Some(6)).unwrap();
    assert!(june.achievements.is_empty());
    assert_eq!(june.tokens, 0);
    assert!(june.busiest_day.is_none());
}

#[test]
fn periods_list_years_and_months_newest_first() {
    let events = vec![
        ev(day(2024, 11, 3), 9, 1, "a", "claude_code", "m", "p"),
        ev(day(2025, 2, 3), 9, 1, "b", "claude_code", "m", "p"),
        ev(day(2025, 2, 9), 9, 1, "c", "claude_code", "m", "p"),
    ];
    let db = testutil::db_with(&events, "UTC");
    let p = periods(&db.conn).unwrap();
    assert_eq!(p.years, vec![2025, 2024]);
    assert_eq!(p.months, vec!["2025-02".to_string(), "2024-11".to_string()]);
}
