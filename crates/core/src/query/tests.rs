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
    // Minutes 0 and 5 (4 zero minutes between), then a 39-minute gap collapsed, then 45 and 50.
    let m: Vec<(i64, i64)> = d
        .minutes
        .iter()
        .map(|m| ((m.ts - t0) / min, m.gap_before))
        .collect();
    assert_eq!(
        m,
        vec![
            (0, 0),
            (1, 0),
            (2, 0),
            (3, 0),
            (4, 0),
            (5, 0),
            (45, 39),
            (46, 0),
            (47, 0),
            (48, 0),
            (49, 0),
            (50, 0)
        ]
    );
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
fn per_minute_spend_sums_to_session_total() {
    let t0 = ms(2026, 3, 2, 10, 0);
    let mut e = Vec::new();
    // 40 requests, several per minute, with one long idle stretch.
    for i in 0..40i64 {
        let off = if i < 20 {
            i * 25_000
        } else {
            3_600_000 + i * 7_000
        };
        let mut x = ev(
            "claude_code",
            "s1",
            &format!("k{i}"),
            "claude-sonnet-4-5",
            t0 + off,
            100 + i,
            10,
        );
        x.cost_reported = Some(0.0125 * (i + 1) as f64);
        e.push(x);
    }
    let db = db_with(&e, "UTC");
    let d = session_detail(&db.conn, "claude_code", "s1", CostMode::Reported)
        .unwrap()
        .unwrap();
    let sum: f64 = d.minutes.iter().map(|m| m.cost).sum();
    let tokens: i64 = d.minutes.iter().map(|m| m.tokens).sum();
    assert!(
        (sum - d.session.cost).abs() < 1e-9,
        "{sum} vs {}",
        d.session.cost
    );
    assert!((sum - 0.0125 * 820.0).abs() < 1e-9);
    assert_eq!(tokens, d.session.tokens.total);
    assert_eq!(d.minutes.iter().filter(|m| m.gap_before > 0).count(), 1);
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

#[test]
fn search_over_100k_sessions_is_fast() {
    let mut db = Db::open_in_memory().unwrap();
    let tx = db.transaction().unwrap();
    tx.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 99999)
         INSERT INTO session(source, session_id, machine, start_ts, end_ts, duration_ms, active_ms,
            events, input, output, reasoning, cache_read, cache_write_5m, cache_write_1h,
            total_tokens, cost_api, cost_reported, cost_best, main_model, project_path,
            project_name, start_day)
         SELECT CASE i % 3 WHEN 0 THEN 'claude_code' WHEN 1 THEN 'codex' ELSE 'gemini_cli' END,
            printf('s-%06d', i), '', 1700000000000 + i * 60000, 1700000000000 + i * 60000 + 600000,
            600000, 300000, 10, 1000, 100, 0, 0, 0, 0, 1100, i % 50 * 0.1, 0, i % 50 * 0.1,
            CASE i % 4 WHEN 0 THEN 'claude-sonnet-4-5' WHEN 1 THEN 'gpt-5' WHEN 2 THEN 'gemini-2.5-pro' ELSE 'claude-opus-4-1' END,
            '/home/demo/work/project-' || (i % 200), 'project-' || (i % 200), 19675 + i / 500
         FROM n;",
    )
    .unwrap();
    Db::refresh_all_search(&tx).unwrap();
    tx.commit().unwrap();
    let cases = [
        ("project-17", 5_500), // prefix: 17 and 170–179
        ("opus", 25_000),
        ("codex sonnet", 8_333),
        ("s-004217", 1),
    ];
    for (text, expect) in cases {
        let q = SessionQuery {
            search: Some(text.into()),
            min_cost: Some(0.5),
            ..Default::default()
        };
        // Warm-up, then time the real query.
        sessions(&db.conn, &Filters::default(), CostMode::Api, &q).unwrap();
        // Best of three: shared CI runners are noisy.
        let mut ms = f64::MAX;
        let mut page = None;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            page = Some(sessions(&db.conn, &Filters::default(), CostMode::Api, &q).unwrap());
            ms = ms.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        let page = page.unwrap();
        let all = SessionQuery {
            search: Some(text.into()),
            ..Default::default()
        };
        let total = sessions(&db.conn, &Filters::default(), CostMode::Api, &all)
            .unwrap()
            .total;
        assert_eq!(total, expect, "{text}");
        assert!(page.total <= total);
        assert!(ms < 200.0, "search {text:?} took {ms:.1} ms");
    }
}

#[test]
fn what_if_reprices_everything_or_only_one_model() {
    use crate::pricing::{Price, ORIGIN_BUNDLED};
    let p = |input: f64, output: f64| Price {
        provider: Some("anthropic".into()),
        input: input / 1e6,
        output: output / 1e6,
        ..Default::default()
    };
    let prices = PriceBook::new(
        vec![
            ("model-a".into(), p(1.0, 2.0), ORIGIN_BUNDLED),
            ("model-b".into(), p(3.0, 6.0), ORIGIN_BUNDLED),
            ("model-c".into(), p(10.0, 20.0), ORIGIN_BUNDLED),
        ],
        Vec::new(),
    );
    let mut db = Db::open_in_memory().unwrap();
    let b = Bucketer::from_name("UTC");
    let tx = db.transaction().unwrap();
    let ctx = RowCtx {
        bucketer: &b,
        prices: &prices,
        machine: "",
        file_id: None,
    };
    let events = [
        ev(
            "claude_code",
            "s1",
            "k1",
            "model-a",
            ms(2026, 3, 1, 10, 0),
            1_000_000,
            1_000_000,
        ),
        ev(
            "claude_code",
            "s1",
            "k2",
            "model-b",
            ms(2026, 3, 1, 11, 0),
            1_000_000,
            0,
        ),
    ];
    Db::upsert_events(&tx, &events, &ctx).unwrap();
    Db::rebuild_all_sessions(&tx).unwrap();
    Db::rebuild_all_rollups(&tx).unwrap();
    tx.commit().unwrap();
    let f = Filters::default();
    // Actual: a = 1 + 2 = 3, b = 3. Everything on c: a = 10 + 20 = 30, b = 10.
    let all = what_if(&db.conn, &f, &prices, "model-c", None).unwrap();
    assert!(all.priced);
    assert!((all.actual - 6.0).abs() < 1e-9, "{}", all.actual);
    assert!((all.what_if - 40.0).abs() < 1e-9, "{}", all.what_if);
    // Only b moves to c: a keeps 3, b becomes 10.
    let one = what_if(&db.conn, &f, &prices, "model-c", Some("model-b")).unwrap();
    assert_eq!(one.source.as_deref(), Some("model-b"));
    assert!((one.what_if - 13.0).abs() < 1e-9, "{}", one.what_if);
    let a = one.rows.iter().find(|r| r.model == "model-a").unwrap();
    assert!((a.what_if - a.actual).abs() < 1e-9);
    // Unknown target.
    assert!(
        !what_if(&db.conn, &f, &prices, "no-such-model-xyz", None)
            .unwrap()
            .priced
    );
}

#[test]
fn project_sessions_count_sessions_that_started_before_the_range() {
    // One long session from March 1 to March 20, one short session on March 20.
    let events = [
        ev(
            "claude_code",
            "long",
            "k1",
            "m",
            ms(2026, 3, 1, 10, 0),
            100,
            0,
        ),
        ev(
            "claude_code",
            "long",
            "k2",
            "m",
            ms(2026, 3, 20, 10, 0),
            100,
            0,
        ),
        ev(
            "claude_code",
            "short",
            "k3",
            "m",
            ms(2026, 3, 20, 11, 0),
            100,
            0,
        ),
    ];
    let db = db_with(&events, "UTC");
    let cal = Calendar {
        today: day(2026, 3, 21),
        week_starts_monday: true,
    };
    let f = Filters {
        from_day: Some(day(2026, 3, 15)),
        ..Default::default()
    };
    let p = projects(&db.conn, &f, CostMode::Api, cal).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].tokens.total, 200);
    assert_eq!(p[0].sessions, 2);
    assert_eq!(p[0].paths, vec!["/home/demo/proj-a".to_string()]);
    // With no range both sessions count once.
    let all = projects(&db.conn, &Filters::default(), CostMode::Api, cal).unwrap();
    assert_eq!(all[0].sessions, 2);
}

#[test]
fn subscription_value_per_billing_period() {
    use crate::pricing::{Price, ORIGIN_BUNDLED};
    let prices = PriceBook::new(
        vec![(
            "m".into(),
            Price {
                input: 1.0 / 1e6,
                output: 0.0,
                ..Default::default()
            },
            ORIGIN_BUNDLED,
        )],
        Vec::new(),
    );
    let mut db = Db::open_in_memory().unwrap();
    let b = Bucketer::from_name("UTC");
    let tx = db.transaction().unwrap();
    let ctx = RowCtx {
        bucketer: &b,
        prices: &prices,
        machine: "",
        file_id: None,
    };
    // Codex: $10 on Jan 10, $4 on Feb 20, $5 on Mar 5. Claude Code: $3 on Apr 1.
    let events = [
        ev(
            "codex",
            "c1",
            "k1",
            "m",
            ms(2026, 1, 10, 10, 0),
            10_000_000,
            0,
        ),
        ev(
            "codex",
            "c2",
            "k2",
            "m",
            ms(2026, 2, 20, 10, 0),
            4_000_000,
            0,
        ),
        ev(
            "codex",
            "c3",
            "k3",
            "m",
            ms(2026, 3, 5, 10, 0),
            5_000_000,
            0,
        ),
        ev(
            "claude_code",
            "a1",
            "k4",
            "m",
            ms(2026, 4, 1, 10, 0),
            3_000_000,
            0,
        ),
    ];
    Db::upsert_events(&tx, &events, &ctx).unwrap();
    Db::rebuild_all_sessions(&tx).unwrap();
    Db::rebuild_all_rollups(&tx).unwrap();
    tx.commit().unwrap();
    let sub = |tool: &str, price: f64, months: u32, start: Option<&str>, end: Option<&str>| {
        Subscription {
            id: None,
            tool: tool.into(),
            plan: "Plus".into(),
            price,
            period_months: months,
            currency: "USD".into(),
            start_date: start.map(Into::into),
            end_date: end.map(Into::into),
        }
    };
    // Monthly $20 from Jan 1 to Feb 28: charged Jan 1 and Feb 1.
    let paid = save_subscription(
        &db.conn,
        &sub("codex", 20.0, 1, Some("2026-01-01"), Some("2026-02-28")),
    )
    .unwrap();
    // Free plan in March.
    let free = save_subscription(
        &db.conn,
        &sub("codex", 0.0, 1, Some("2026-03-01"), Some("2026-03-31")),
    )
    .unwrap();
    // Yearly $200 from Jan 31, still running; one planned for later.
    save_subscription(
        &db.conn,
        &sub("claude_code", 200.0, 12, Some("2026-01-31"), None),
    )
    .unwrap();
    save_subscription(
        &db.conn,
        &sub("claude_code", 20.0, 1, Some("2026-05-01"), None),
    )
    .unwrap();
    assert!(save_subscription(&db.conn, &sub("codex", 1.0, 0, None, None)).is_err());
    assert!(save_subscription(
        &db.conn,
        &sub("codex", 1.0, 1, Some("2026-02-01"), Some("2026-01-01"))
    )
    .is_err());
    // An early reset in February returned capacity worth $6; scheduled resets add nothing.
    for (kind, at, value) in [
        ("unscheduled", ms(2026, 2, 10, 12, 0), 6.0),
        ("scheduled", ms(2026, 2, 12, 12, 0), 9.0),
    ] {
        db.conn
            .execute(
                "INSERT INTO limit_reset(tool, window, kind, at, value_usd) VALUES ('codex', 'weekly', ?1, ?2, ?3)",
                rusqlite::params![kind, at, value],
            )
            .unwrap();
    }
    let today = day(2026, 4, 1);
    let v = subscription_value(&db.conn, today).unwrap();

    let codex = v.iter().find(|v| v.tool == "codex").unwrap();
    assert!(!codex.active);
    assert_eq!(codex.next_charge_day, None);
    let p = codex.plans.iter().find(|p| p.id == paid).unwrap();
    assert_eq!(p.status, PlanStatus::Expired);
    assert_eq!(p.cycles.len(), 2);
    // Newest first: February, then January.
    assert_eq!(p.cycles[0].charge_day, day(2026, 2, 1));
    assert_eq!(p.cycles[0].to_day, day(2026, 2, 28));
    assert!((p.cycles[0].api_cost - 4.0).abs() < 1e-9);
    assert_eq!(p.cycles[0].requests, 1);
    assert!((p.cycles[1].api_cost - 10.0).abs() < 1e-9);
    assert!((p.cycles[1].multiple.unwrap() - 0.5).abs() < 1e-9);
    assert!((p.paid - 40.0).abs() < 1e-9);
    assert!((p.multiple.unwrap() - 14.0 / 40.0).abs() < 1e-9);
    let f = codex.plans.iter().find(|p| p.id == free).unwrap();
    assert_eq!(f.paid, 0.0);
    assert_eq!(f.multiple, None);
    assert!((f.api_cost - 5.0).abs() < 1e-9);
    assert!((codex.api_cost - 19.0).abs() < 1e-9, "{}", codex.api_cost);
    assert!((codex.paid - 40.0).abs() < 1e-9);
    assert!((p.cycles[0].bonus_usd - 6.0).abs() < 1e-9);
    assert_eq!(p.cycles[1].bonus_usd, 0.0);
    assert!((p.bonus_usd - 6.0).abs() < 1e-9);
    assert!((codex.bonus_usd - 6.0).abs() < 1e-9);
    assert!((codex.multiple_with_bonus.unwrap() - 25.0 / 40.0).abs() < 1e-9);

    let cc = v.iter().find(|v| v.tool == "claude_code").unwrap();
    assert!(cc.active);
    let yearly = &cc.plans[0];
    assert_eq!(yearly.status, PlanStatus::Active);
    assert_eq!(yearly.cycles.len(), 1);
    assert!(yearly.cycles[0].current);
    assert_eq!(yearly.cycles[0].period_end_day, day(2027, 1, 30));
    assert_eq!(yearly.cycles[0].to_day, today);
    assert!((yearly.paid - 200.0).abs() < 1e-9);
    assert_eq!(yearly.next_charge_day, Some(day(2027, 1, 31)));
    assert_eq!(cc.plans[1].status, PlanStatus::Upcoming);
    assert!(cc.plans[1].cycles.is_empty());
    // The plan starting in May is the next charge.
    assert_eq!(cc.next_charge_day, Some(day(2026, 5, 1)));

    // A plan that ends on a charge day is not charged again that day.
    let edge = save_subscription(
        &db.conn,
        &sub("cursor", 20.0, 1, Some("2026-01-01"), Some("2026-03-01")),
    )
    .unwrap();
    let v = subscription_value(&db.conn, today).unwrap();
    let c = v.iter().find(|v| v.tool == "cursor").unwrap();
    let p = c.plans.iter().find(|p| p.id == edge).unwrap();
    assert_eq!(p.cycles.len(), 2);
    assert_eq!(p.cycles[0].to_day, day(2026, 3, 1));
}

#[test]
fn limits_drop_windows_of_an_older_plan() {
    use crate::model::LimitSnapshot;
    let mut db = db_with(&[ev("codex", "s", "k", "gpt-5", 9_000, 1, 1)], "UTC");
    let w = |window: &str, minutes: i64, plan: &str, at: i64| LimitSnapshot {
        tool: "codex".into(),
        window: window.into(),
        used_percent: Some(10.0),
        window_minutes: Some(minutes),
        resets_at: None,
        observed_at: at,
        is_estimate: false,
        origin: "codex_log".into(),
        plan: Some(plan.into()),
    };
    let tx = db.transaction().unwrap();
    Db::insert_limits(
        &tx,
        &[
            w("43200m", 43_200, "free", 1_000),
            w("5h", 300, "plus", 5_000),
            w("weekly", 10_080, "plus", 5_000),
        ],
    )
    .unwrap();
    tx.commit().unwrap();
    let l = limits(&db.conn, 10_000).unwrap();
    let names: Vec<&str> = l.iter().map(|w| w.window.as_str()).collect();
    assert_eq!(names, vec!["5h", "weekly"]);
}

#[test]
fn limits_of_idle_tools_without_a_subscription_are_hidden() {
    use crate::model::LimitSnapshot;
    let now = ms(2026, 3, 18, 12, 0);
    let sub = |tool: &str, start: &str, end: &str| Subscription {
        id: None,
        tool: tool.into(),
        plan: "Pro".into(),
        price: 20.0,
        period_months: 1,
        currency: "USD".into(),
        start_date: Some(start.into()),
        end_date: Some(end.into()),
    };
    let snap = |tool: &str, estimate: bool| LimitSnapshot {
        tool: tool.into(),
        window: "5h".into(),
        used_percent: Some(10.0),
        window_minutes: Some(300),
        resets_at: None,
        observed_at: now - 3_600_000,
        is_estimate: estimate,
        origin: "test".into(),
        plan: None,
    };
    // codex used yesterday, gemini 40 days ago, cursor 40 days ago but paid for until April.
    let mut db = db_with(
        &[
            ev("codex", "s1", "k1", "gpt-5", now - 86_400_000, 1, 1),
            ev(
                "gemini",
                "s2",
                "k2",
                "gemini-2.5-pro",
                now - 40 * 86_400_000,
                1,
                1,
            ),
            ev("cursor", "s3", "k3", "gpt-5", now - 40 * 86_400_000, 1, 1),
        ],
        "UTC",
    );
    save_subscription(&db.conn, &sub("cursor", "2026-01-01", "2026-04-01")).unwrap();
    save_subscription(&db.conn, &sub("gemini", "2025-01-01", "2026-03-01")).unwrap();
    let tx = db.transaction().unwrap();
    Db::insert_limits(
        &tx,
        &[
            snap("codex", false),
            snap("gemini", false),
            snap("cursor", false),
            snap("claude_code", true),
        ],
    )
    .unwrap();
    tx.commit().unwrap();
    let tools: Vec<String> = limits(&db.conn, now)
        .unwrap()
        .into_iter()
        .map(|w| w.tool)
        .collect();
    // gemini's plan ended, claude_code only had an estimate (never shown).
    assert_eq!(tools, vec!["codex", "cursor"]);
}

#[test]
fn fresh_api_limits_win_over_newer_status_line_values() {
    use crate::model::LimitSnapshot;
    let now = ms(2026, 3, 18, 12, 0);
    let snap = |origin: &str, at: i64, used: f64| LimitSnapshot {
        tool: "claude_code".into(),
        window: "5h".into(),
        used_percent: Some(used),
        window_minutes: Some(300),
        resets_at: Some(now + 3_600_000),
        observed_at: at,
        is_estimate: false,
        origin: origin.into(),
        plan: None,
    };
    let mut db = db_with(
        &[ev(
            "claude_code",
            "s1",
            "k1",
            "claude-sonnet-4-5",
            now - 60_000,
            1,
            1,
        )],
        "UTC",
    );
    let tx = db.transaction().unwrap();
    Db::insert_limits(
        &tx,
        &[
            snap("claude_oauth", now - 5 * 60_000, 40.0),
            snap("claude_statusline", now - 60_000, 38.0),
        ],
    )
    .unwrap();
    tx.commit().unwrap();
    let l = limits(&db.conn, now).unwrap();
    assert_eq!(
        (l[0].origin.as_str(), l[0].used_percent),
        ("claude_oauth", Some(40.0))
    );
    // Twenty minutes later the API answer is stale: the status line takes over.
    let l = limits(&db.conn, now + 20 * 60_000).unwrap();
    assert_eq!(l[0].origin, "claude_statusline");
}

#[test]
fn active_hours_count_parallel_tools_once() {
    // Day 1: Claude Code 10:00–10:30 every 10 min, Codex 10:05–10:25 side by side, then a
    // 40-minute pause and one more request at 11:10.
    let mut e = Vec::new();
    for (i, m) in [0, 10, 20, 30].iter().enumerate() {
        e.push(ev(
            "claude_code",
            "c1",
            &format!("c{i}"),
            "claude-sonnet-4-5",
            ms(2026, 3, 2, 10, *m),
            10,
            1,
        ));
    }
    for (i, m) in [5, 15, 25].iter().enumerate() {
        e.push(ev(
            "codex",
            "x1",
            &format!("x{i}"),
            "gpt-5",
            ms(2026, 3, 2, 10, *m),
            10,
            1,
        ));
    }
    e.push(ev(
        "claude_code",
        "c2",
        "c9",
        "claude-sonnet-4-5",
        ms(2026, 3, 2, 11, 10),
        10,
        1,
    ));
    // Day 2: 20 minutes.
    e.push(ev(
        "codex",
        "x2",
        "y0",
        "gpt-5",
        ms(2026, 3, 3, 9, 0),
        10,
        1,
    ));
    e.push(ev(
        "codex",
        "x2",
        "y1",
        "gpt-5",
        ms(2026, 3, 3, 9, 10),
        10,
        1,
    ));
    e.push(ev(
        "codex",
        "x2",
        "y2",
        "gpt-5",
        ms(2026, 3, 3, 9, 20),
        10,
        1,
    ));
    let db = db_with(&e, "UTC");
    let a = active_hours(&db.conn, &Filters::default()).unwrap();
    assert_eq!(a.days.len(), 2);
    let d1 = &a.days[0];
    assert_eq!(d1.day, day(2026, 3, 2));
    // 10:00 → 10:30 is 30 minutes of wall-clock time; the pause to 11:10 is not counted.
    assert_eq!(d1.active_ms, 30 * 60_000);
    assert_eq!(
        d1.by_source,
        vec![
            ("claude_code".to_string(), 30 * 60_000),
            ("codex".to_string(), 20 * 60_000)
        ]
    );
    assert_eq!(d1.sessions, 3);
    assert_eq!(a.days[1].active_ms, 20 * 60_000);
    assert_eq!(a.total_ms, 50 * 60_000);
    assert_eq!(a.avg_ms, 25 * 60_000);
    assert_eq!(a.max_day, Some(day(2026, 3, 2)));

    // Filters: one tool, one day.
    let only = Filters {
        sources: vec!["codex".into()],
        ..Default::default()
    };
    let c = active_hours(&db.conn, &only).unwrap();
    assert_eq!(c.days[0].active_ms, 20 * 60_000);
    let d2 = Filters {
        from_day: Some(day(2026, 3, 3)),
        ..Default::default()
    };
    assert_eq!(active_hours(&db.conn, &d2).unwrap().days.len(), 1);
}
