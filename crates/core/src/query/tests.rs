use std::collections::BTreeSet;

use chrono::{NaiveDate, TimeZone, Utc};

use super::*;
use crate::db::{Db, RowCtx};
use crate::model::{Tokens, UsageEvent};
use crate::pricing::PriceBook;
use crate::tz::Bucketer;

fn ms(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0)
        .unwrap()
        .timestamp_millis()
}

fn day(y: i32, m: u32, d: u32) -> i64 {
    day_number(NaiveDate::from_ymd_opt(y, m, d).unwrap())
}

fn ev(
    source: &str,
    session: &str,
    key: &str,
    model: &str,
    ts: i64,
    input: i64,
    output: i64,
) -> UsageEvent {
    let mut e = UsageEvent::new(source, key, model, ts);
    e.session_id = Some(session.into());
    e.project_path = Some("/home/demo/proj-a".into());
    e.tokens = Tokens {
        input,
        output,
        ..Default::default()
    };
    e
}

fn db_with(events: &[UsageEvent], tz: &str) -> Db {
    let mut db = Db::open_in_memory().unwrap();
    let b = Bucketer::from_name(tz);
    let prices = PriceBook::new(Vec::new(), Vec::new());
    let tx = db.transaction().unwrap();
    let ctx = RowCtx {
        bucketer: &b,
        prices: &prices,
        machine: "",
        file_id: None,
    };
    Db::upsert_events(&tx, events, &ctx).unwrap();
    Db::rebuild_all_sessions(&tx).unwrap();
    Db::rebuild_all_rollups(&tx).unwrap();
    tx.commit().unwrap();
    db
}

#[test]
fn late_utc_event_lands_on_next_local_day() {
    // 23:30 UTC on Jan 1 is 02:30 on Jan 2 in Moscow (UTC+3), and still Jan 1 in UTC.
    let e = [ev(
        "codex",
        "s1",
        "k1",
        "gpt-5",
        ms(2026, 1, 1, 23, 30),
        100,
        10,
    )];
    let f = Filters::default();
    for (tz, want) in [
        ("Europe/Moscow", day(2026, 1, 2)),
        ("UTC", day(2026, 1, 1)),
        ("America/New_York", day(2026, 1, 1)),
    ] {
        let db = db_with(&e, tz);
        let d = daily(&db.conn, &f, CostMode::Api).unwrap();
        assert_eq!(d.keys().copied().collect::<Vec<_>>(), vec![want], "{tz}");
        let s = sessions(&db.conn, &f, CostMode::Api, &SessionQuery::default()).unwrap();
        assert_eq!(s.rows.len(), 1);
    }
}

#[test]
fn rebucket_moves_days_and_session_start() {
    let e = [ev(
        "codex",
        "s1",
        "k1",
        "gpt-5",
        ms(2026, 1, 1, 23, 30),
        100,
        10,
    )];
    let mut db = db_with(&e, "UTC");
    db.rebucket_all(&Bucketer::from_name("Asia/Tokyo")).unwrap();
    let f = Filters {
        from_day: Some(day(2026, 1, 2)),
        to_day: Some(day(2026, 1, 2)),
        ..Default::default()
    };
    assert_eq!(
        totals(&db.conn, &f, CostMode::Api).unwrap().tokens.total,
        110
    );
    assert_eq!(
        sessions(&db.conn, &f, CostMode::Api, &SessionQuery::default())
            .unwrap()
            .total,
        1
    );
}

#[test]
fn streak_math() {
    let s = |v: &[i64]| v.iter().copied().collect::<BTreeSet<_>>();
    let st = streaks(&s(&[1, 2, 3, 7, 8, 9, 10, 15, 16]), 16);
    assert_eq!(
        (
            st.current,
            st.longest,
            st.longest_from,
            st.longest_to,
            st.active_days
        ),
        (2, 4, Some(7), Some(10), 9)
    );
    // Yesterday still counts as the current streak; two days ago does not.
    assert_eq!(streaks(&s(&[14, 15]), 16).current, 2);
    assert_eq!(streaks(&s(&[13, 14]), 16).current, 0);
    let empty = streaks(&BTreeSet::new(), 5);
    assert_eq!(
        (empty.current, empty.longest, empty.longest_from),
        (0, 0, None)
    );
}

#[test]
fn bucket_starts() {
    // 2026-12-14 is a Monday.
    let mon = day(2026, 12, 14);
    assert_eq!(bucket_start(mon + 3, Granularity::Week, true), mon);
    assert_eq!(bucket_start(mon, Granularity::Week, true), mon);
    assert_eq!(bucket_start(mon, Granularity::Week, false), mon - 1);
    assert_eq!(bucket_start(mon - 1, Granularity::Week, false), mon - 1);
    assert_eq!(
        bucket_start(mon, Granularity::Month, true),
        day(2026, 12, 1)
    );
    let r = bucket_range(day(2026, 11, 20), day(2027, 1, 3), Granularity::Month, true);
    assert_eq!(r, vec![day(2026, 11, 1), day(2026, 12, 1), day(2027, 1, 1)]);
}

#[test]
fn session_lengths_and_detail() {
    let t0 = ms(2026, 3, 2, 10, 0);
    let min = 60_000;
    let e = [
        ev("claude_code", "s1", "a", "claude-sonnet-4-5", t0, 10, 1),
        ev(
            "claude_code",
            "s1",
            "b",
            "claude-sonnet-4-5",
            t0 + 5 * min,
            10,
            1,
        ),
        // 40-minute gap: counted in duration, not in active time.
        ev(
            "claude_code",
            "s1",
            "c",
            "claude-opus-4-6",
            t0 + 45 * min,
            10,
            1,
        ),
        ev(
            "claude_code",
            "s1",
            "d",
            "claude-sonnet-4-5",
            t0 + 50 * min,
            10,
            1,
        ),
        ev("codex", "s2", "e", "gpt-5", t0, 1000, 5),
    ];
    let db = db_with(&e, "UTC");
    let q = SessionQuery {
        sort: SessionSort::Duration,
        ..Default::default()
    };
    let page = sessions(&db.conn, &Filters::default(), CostMode::Api, &q).unwrap();
    assert_eq!(page.total, 2);
    let s1 = &page.rows[0];
    assert_eq!(
        (
            s1.session_id.as_str(),
            s1.duration_ms,
            s1.active_ms,
            s1.events
        ),
        ("s1", 50 * min, 10 * min, 4)
    );
    assert_eq!(s1.model.as_deref(), Some("claude-sonnet-4-5"));
    let d = session_detail(&db.conn, "claude_code", "s1", CostMode::Api)
        .unwrap()
        .unwrap();
    assert_eq!(d.events.len(), 4);
    assert_eq!(d.models.len(), 2);
    // Search by project name.
    let q = SessionQuery {
        search: Some("proj-a".into()),
        ..Default::default()
    };
    assert_eq!(
        sessions(&db.conn, &Filters::default(), CostMode::Api, &q)
            .unwrap()
            .total,
        2
    );
    let q = SessionQuery {
        search: Some("nope%".into()),
        ..Default::default()
    };
    assert_eq!(
        sessions(&db.conn, &Filters::default(), CostMode::Api, &q)
            .unwrap()
            .total,
        0
    );
}

#[test]
fn breakdown_overview_and_filters() {
    let today = day(2026, 12, 14);
    let at = |d: i64, h: u32| Bucketer::from_name("UTC").day_start_ms(d) + h as i64 * 3_600_000;
    let e = [
        ev(
            "claude_code",
            "s1",
            "a",
            "claude-sonnet-4-5",
            at(today, 9),
            100,
            0,
        ),
        ev(
            "claude_code",
            "s1",
            "b",
            "claude-sonnet-4-5",
            at(today, 10),
            100,
            0,
        ),
        ev("codex", "s2", "c", "gpt-5", at(today - 1, 23), 50, 0),
        ev("codex", "s3", "d", "gpt-5", at(today - 10, 3), 1000, 0),
    ];
    let db = db_with(&e, "UTC");
    let f = Filters::default();
    let rows = breakdown(&db.conn, &f, CostMode::Api, Dimension::Source).unwrap();
    let by: HashMap<_, _> = rows
        .iter()
        .map(|r| (r.key.clone(), (r.tokens.total, r.sessions)))
        .collect();
    assert_eq!(by["claude_code"], (200, 1));
    assert_eq!(by["codex"], (1050, 2));

    let cal = Calendar {
        today,
        week_starts_monday: true,
    };
    let o = overview(&db.conn, &f, CostMode::Api, cal).unwrap();
    assert_eq!(o.today.tokens, 200);
    assert_eq!(o.today.prev_tokens, 50);
    assert_eq!(o.week.tokens, 200); // Monday: the week is just today.
    assert_eq!(o.month.tokens, 250 + 1000);
    assert_eq!(o.all_time.tokens.total, 1250);
    assert_eq!(o.streaks.current, 2);
    assert_eq!(o.last30.len(), 30);
    assert_eq!(o.sessions, 3);
    assert_eq!(o.most_active_day.as_ref().map(|d| d.day), Some(today - 10));

    let only = Filters {
        sources: vec!["codex".into()],
        from_day: Some(today - 1),
        ..Default::default()
    };
    assert_eq!(
        totals(&db.conn, &only, CostMode::Api).unwrap().tokens.total,
        50
    );

    let ts = token_series(&db.conn, &f, CostMode::Api, Granularity::Day, cal).unwrap();
    assert_eq!(ts.buckets.len(), 11);
    let tp = time_patterns(&db.conn, &f, CostMode::Api, Some(2026), cal).unwrap();
    assert_eq!(
        tp.hour_dow.iter().flatten().filter(|v| **v > 0.0).count(),
        4
    );

    let p = projects(&db.conn, &f, CostMode::Api, cal).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].name, "proj-a");
    assert_eq!(p[0].sessions, 3);
}

#[test]
fn chronotypes() {
    let mut h = [0.0; 24];
    h[1] = 10.0;
    h[2] = 10.0;
    h[23] = 5.0;
    assert_eq!(chronotype(&h), "night_owl");
    let mut h = [0.0; 24];
    for v in h.iter_mut().take(17).skip(9) {
        *v = 5.0;
    }
    assert_eq!(chronotype(&h), "nine_to_five");
    assert_eq!(chronotype(&[0.0; 24]), "none");
}
