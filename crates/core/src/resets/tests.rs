use super::*;
use crate::db::Db;
use crate::model::{LimitSnapshot, UsageEvent};
use crate::testutil;

const T0: i64 = 1_797_000_000_000;

fn snap(window: &str, at: i64, used: f64, resets_at: i64, origin: &str) -> LimitSnapshot {
    LimitSnapshot {
        tool: "claude_code".into(),
        window: window.into(),
        used_percent: Some(used),
        window_minutes: Some(if window == "5h" { 300 } else { 10080 }),
        resets_at: Some(resets_at),
        observed_at: at,
        is_estimate: false,
        origin: origin.into(),
        plan: None,
    }
}

fn put(db: &mut Db, snaps: &[LimitSnapshot]) {
    let tx = db.transaction().unwrap();
    Db::insert_limits(&tx, snaps).unwrap();
    tx.commit().unwrap();
}

fn spent(ts: i64, cost: f64) -> UsageEvent {
    let mut e = UsageEvent::new("claude_code", format!("k{ts}"), "claude-sonnet-4-5", ts);
    e.tokens.output = 1000;
    e.cost_reported = Some(cost);
    e
}

fn grant(left: i64) -> Banked {
    Banked {
        eligible: true,
        ineligible_reason: None,
        grants: vec![Grant {
            label: "Holiday reset".into(),
            resets_total: 2,
            resets_left: left,
            starts_at: Some(T0 - DAY),
            ends_at: Some(T0 + 10 * DAY),
            clears: vec!["5h".into()],
            paused: false,
            usable_now: true,
            unavailable_reason: None,
        }],
    }
}

#[test]
fn scheduled_early_and_banked_resets_are_told_apart() {
    let mut db = testutil::db_with(&[spent(T0 - HOUR, 4.0), spent(T0 + 3 * HOUR, 2.0)], "UTC");
    let r1 = T0 + 2 * HOUR;
    // Window 1: 60 % an hour before its reset, then back to 0 after it: scheduled.
    put(
        &mut db,
        &[
            snap("5h", T0, 60.0, r1, "claude_statusline"),
            snap("5h", r1 + 10 * MIN, 0.0, r1 + 5 * HOUR, "claude_oauth"),
        ],
    );
    assert!(detect(&db.conn).unwrap().is_empty());
    // Window 2: 50 % with three hours to go, then 2 %: an unscheduled reset.
    let r2 = r1 + 5 * HOUR;
    put(
        &mut db,
        &[
            snap("5h", r1 + HOUR, 50.0, r2, "claude_oauth"),
            snap("5h", r1 + 2 * HOUR, 2.0, r1 + 7 * HOUR, "claude_oauth"),
        ],
    );
    let early = detect(&db.conn).unwrap();
    assert_eq!(early.len(), 1);
    assert_eq!(early[0].kind, ResetKind::Unscheduled);
    assert_eq!(early[0].used_before, Some(50.0));
    assert_eq!(early[0].expected_at, Some(r2));
    // Worth the spend of that window so far (the event at T0 + 3 h).
    assert_eq!(early[0].value_usd, Some(2.0));
    // Window 3: a saved reset was spent at the same time: banked.
    let r3 = r1 + 7 * HOUR;
    store_banked(&db.conn, "claude_code", r1 + 2 * HOUR + MIN, &grant(2)).unwrap();
    put(
        &mut db,
        &[snap("5h", r1 + 3 * HOUR, 80.0, r3, "claude_oauth")],
    );
    store_banked(&db.conn, "claude_code", r1 + 3 * HOUR + 30 * MIN, &grant(1)).unwrap();
    put(
        &mut db,
        &[snap(
            "5h",
            r1 + 3 * HOUR + 31 * MIN,
            0.0,
            r1 + 8 * HOUR,
            "claude_oauth",
        )],
    );
    let early = detect(&db.conn).unwrap();
    assert_eq!(early.len(), 1);
    assert_eq!(early[0].kind, ResetKind::Banked);
    assert_eq!(early[0].label.as_deref(), Some("Holiday reset"));
    // Running again finds nothing new.
    assert!(detect(&db.conn).unwrap().is_empty());
    let all = list(&db.conn, 0, i64::MAX, None).unwrap();
    let kinds: Vec<_> = all.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        vec![
            ResetKind::Banked,
            ResetKind::Unscheduled,
            ResetKind::Scheduled
        ]
    );
    assert_eq!(
        list(&db.conn, 0, i64::MAX, Some(ResetKind::Banked))
            .unwrap()
            .len(),
        1
    );
    // Bonus: two early resets, 130 points of the 5-hour window.
    let b = bonus(&db.conn, None, r1 + 4 * HOUR).unwrap();
    assert_eq!((b.all.resets, b.all.banked, b.all.unscheduled), (2, 1, 1));
    assert_eq!(
        b.all.percent,
        vec![("claude_code".to_string(), "5h".to_string(), 130.0)]
    );
    assert_eq!(b.week, b.all);
    assert_eq!(
        bonus(&db.conn, None, r1 + 40 * DAY).unwrap().month.resets,
        0
    );
}

#[test]
fn small_steps_and_one_reset_seen_twice_are_not_resets() {
    let mut db = testutil::db_with(&[], "UTC");
    let r = T0 + 3 * HOUR;
    put(
        &mut db,
        &[
            snap("weekly", T0, 40.0, r, "claude_oauth"),
            snap("weekly", T0 + MIN, 36.0, r, "claude_statusline"),
            snap("weekly", T0 + 2 * MIN, 41.0, r, "claude_oauth"),
        ],
    );
    assert!(detect(&db.conn).unwrap().is_empty());
    // The same early reset reported by two origins a minute apart is stored once.
    put(
        &mut db,
        &[
            snap("weekly", T0 + 10 * MIN, 1.0, r + 7 * DAY, "claude_oauth"),
            snap("weekly", T0 + 11 * MIN, 41.0, r, "claude_statusline"),
            snap(
                "weekly",
                T0 + 12 * MIN,
                1.0,
                r + 7 * DAY,
                "claude_statusline",
            ),
        ],
    );
    assert_eq!(detect(&db.conn).unwrap().len(), 1);
    assert_eq!(list(&db.conn, 0, i64::MAX, None).unwrap().len(), 1);
}

#[test]
fn extra_usage_and_saved_resets_are_stored_when_they_change() {
    let db = testutil::db_with(&[], "UTC");
    let e = ExtraUsage {
        is_enabled: true,
        monthly_limit: Some(50.0),
        used: Some(10.0),
        utilization: Some(20.0),
        spend: vec![("total".into(), 10.0)],
    };
    assert!(store_extra(&db.conn, "claude_code", T0, &e).unwrap());
    assert!(!store_extra(&db.conn, "claude_code", T0 + MIN, &e).unwrap());
    let more = ExtraUsage {
        used: Some(12.0),
        ..e.clone()
    };
    assert!(store_extra(&db.conn, "claude_code", T0 + 2 * MIN, &more).unwrap());
    assert_eq!(
        extra(&db.conn, "claude_code").unwrap().unwrap(),
        (T0 + 2 * MIN, more)
    );
    // Unchanged for an hour: stored again so the timeline stays current.
    assert!(store_banked(&db.conn, "claude_code", T0, &grant(2)).unwrap());
    assert!(!store_banked(&db.conn, "claude_code", T0 + MIN, &grant(2)).unwrap());
    assert!(store_banked(&db.conn, "claude_code", T0 + HOUR, &grant(2)).unwrap());
    let (_, b) = banked_at(&db.conn, "claude_code", i64::MAX)
        .unwrap()
        .unwrap();
    assert_eq!(b.available(), 2);
    assert_eq!(window_id("seven_day_opus"), "model_weekly:opus");
}

#[test]
fn unused_share_of_closed_windows() {
    let mut db = testutil::db_with(&[], "UTC");
    let (r1, r2, r3) = (T0 + HOUR, T0 + 6 * HOUR, T0 + 11 * HOUR);
    put(
        &mut db,
        &[
            snap("5h", T0 - 2 * HOUR, 40.0, r1, "claude_oauth"),
            snap("5h", T0, 70.0, r1 + MIN, "claude_oauth"),
            snap("5h", T0 + 2 * HOUR, 60.0, r2, "claude_oauth"),
            snap("5h", T0 + 5 * HOUR, 104.0, r2, "claude_oauth"),
            // Still open at `now`: not counted.
            snap("5h", T0 + 7 * HOUR, 10.0, r3, "claude_oauth"),
        ],
    );
    let u = unused(&db.conn, T0 - DAY, T0 + 7 * HOUR).unwrap();
    assert_eq!(u.len(), 1);
    assert_eq!(u[0].closed, 2);
    assert!((u[0].avg_unused_pct - 15.0).abs() < 1e-9, "{u:?}");
    assert!((u[0].windows_lost - 0.3).abs() < 1e-9, "{u:?}");
}

#[test]
fn heatmap_puts_rises_in_their_local_hour() {
    let mut db = testutil::db_with(&[], "UTC");
    let (r1, r2) = (T0 + HOUR, T0 + 6 * HOUR);
    put(
        &mut db,
        &[
            snap("5h", T0, 10.0, r1, "claude_oauth"), // Fri 14:40
            snap("5h", T0 + 20 * MIN, 30.0, r1, "claude_oauth"), // 15:00, +20
            snap("5h", T0 + 40 * MIN, 25.0, r1, "claude_oauth"), // a drop: nothing
            snap("5h", T0 + 2 * HOUR, 5.0, r2, "claude_oauth"), // new window: nothing
            snap("5h", T0 + 140 * MIN, 15.0, r2, "claude_oauth"), // 17:00, +10
        ],
    );
    let b = crate::tz::Bucketer::from_name("UTC");
    let h = heatmap(&db.conn, "claude_code", "5h", &b, T0 - DAY, T0 + DAY).unwrap();
    assert_eq!(h.cells.len(), 7);
    assert_eq!(h.cells[4][15], 20.0);
    assert_eq!(h.cells[4][17], 10.0);
    assert_eq!(h.cells.iter().flatten().sum::<f64>(), 30.0);
    assert_eq!(h.max, 20.0);
    // In another time zone the same rises land in other hours.
    let b = crate::tz::Bucketer::from_name("Asia/Tokyo");
    let h = heatmap(&db.conn, "claude_code", "5h", &b, T0 - DAY, T0 + DAY).unwrap();
    assert_eq!(h.cells[5][0], 20.0); // Sat 00:00 in Tokyo
}

#[test]
fn extra_usage_is_projected_to_the_end_of_the_month() {
    let db = testutil::db_with(&[], "UTC");
    let dec1 = T0 - 10 * DAY - 14 * HOUR - 40 * MIN;
    let e = |used: f64| ExtraUsage {
        is_enabled: true,
        monthly_limit: Some(100.0),
        used: Some(used),
        utilization: Some(used),
        spend: Vec::new(),
    };
    store_extra(&db.conn, "claude_code", dec1, &e(0.0)).unwrap();
    store_extra(&db.conn, "claude_code", dec1 + 10 * DAY, &e(20.0)).unwrap();
    let b = crate::tz::Bucketer::from_name("UTC");
    // 2 USD a day, 21 days left in December.
    let f = extra_forecast(&db.conn, "claude_code", &b, dec1 + 10 * DAY)
        .unwrap()
        .unwrap();
    assert_eq!(f.used, 20.0);
    assert!((f.projected - 62.0).abs() < 1e-6, "{f:?}");
    assert!((f.projected_pct.unwrap() - 62.0).abs() < 1e-6);
    assert_eq!(f.month_end, dec1 + 31 * DAY);
    // Turned off: no forecast.
    let off = ExtraUsage {
        is_enabled: false,
        ..e(20.0)
    };
    store_extra(&db.conn, "claude_code", dec1 + 10 * DAY + MIN, &off).unwrap();
    assert!(
        extra_forecast(&db.conn, "claude_code", &b, dec1 + 10 * DAY + MIN)
            .unwrap()
            .is_none()
    );
}
