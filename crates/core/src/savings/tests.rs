use chrono::{TimeZone, Utc};

use super::*;
use crate::model::UsageEvent;
use crate::pricing::{Price, PriceBook, ORIGIN_BUNDLED};
use crate::testutil::db_with;
use crate::tz::day_number;

fn price(input: f64, output: f64, cr: f64, cw: f64, cw1h: f64) -> Price {
    Price {
        provider: Some("anthropic".into()),
        input: input * 1e-6,
        output: output * 1e-6,
        cache_read: Some(cr * 1e-6),
        cache_write: Some(cw * 1e-6),
        cache_write_1h: Some(cw1h * 1e-6),
        ..Default::default()
    }
}

fn book(with_cheaper: bool) -> PriceBook {
    let mut c = vec![
        ("claude-sonnet-4-5", price(3.0, 15.0, 0.3, 3.75, 6.0)),
        ("claude-sonnet-4-6", price(3.0, 15.0, 0.3, 3.75, 6.0)),
        ("claude-opus-4-1", price(15.0, 75.0, 1.5, 18.75, 30.0)),
    ];
    if with_cheaper {
        c.push(("claude-opus-4-5", price(5.0, 25.0, 0.5, 6.25, 10.0)));
        c.push(("claude-opus-4-6", price(5.0, 25.0, 0.5, 6.25, 10.0)));
        c.push(("claude-haiku-4-5", price(1.0, 5.0, 0.1, 1.25, 2.0)));
    }
    PriceBook::new(
        c.into_iter()
            .map(|(k, p)| (k.to_string(), p, ORIGIN_BUNDLED))
            .collect(),
        Vec::new(),
    )
}

#[allow(clippy::too_many_arguments)]
fn ev(
    key: &str,
    session: &str,
    model: &str,
    input: i64,
    output: i64,
    cache_read: i64,
    cw1h: i64,
    fast: bool,
) -> UsageEvent {
    let ts = Utc
        .with_ymd_and_hms(2026, 3, 2, 12, 0, 0)
        .unwrap()
        .timestamp_millis();
    let mut e = UsageEvent::new("claude_code", key, model, ts);
    e.session_id = Some(session.into());
    e.tokens.input = input;
    e.tokens.output = output;
    e.tokens.cache_read = cache_read;
    e.tokens.cache_write_1h = cw1h;
    e.is_fast = fast;
    e
}

fn events() -> Vec<UsageEvent> {
    vec![
        ev(
            "e1",
            "s1",
            "claude-sonnet-4-5",
            100_000,
            2000,
            900_000,
            0,
            false,
        ),
        ev(
            "e2",
            "s2",
            "claude-opus-4-1",
            600_000,
            5000,
            400_000,
            0,
            false,
        ),
        // The only simple request: 300 output tokens, 5k prompt.
        ev("e3", "s3", "claude-sonnet-4-5", 5000, 300, 0, 0, false),
        ev(
            "e4",
            "s4",
            "claude-sonnet-4-6",
            1000,
            500,
            100_000,
            200_000,
            false,
        ),
        ev("e5", "s5", "claude-opus-4-6", 10_000, 1000, 0, 0, true),
        // 150k context on a 200k window (default 60% threshold = 120k), twice.
        ev("e6", "s6", "claude-haiku-4-5", 0, 100, 150_000, 0, false),
        ev("e7", "s6", "claude-haiku-4-5", 0, 100, 150_000, 0, false),
    ]
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn hand_computed_savings() {
    let db = db_with(&events(), "UTC");
    let d = day_number(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
    let f = Filters {
        from_day: Some(d),
        to_day: Some(d),
        ..Default::default()
    };
    let s = savings(&db.conn, &f, &book(true), &AppSettings::default(), d).unwrap();
    assert_eq!(s.days, 1);
    // Cache: 900k × (3 − 0.3) + 400k × (15 − 1.5) + 100k × (3 − 0.3) + 300k × (1 − 0.1), per 1M.
    assert!(
        close(s.cache_saved, 2.43 + 5.4 + 0.27 + 0.27),
        "{}",
        s.cache_saved
    );
    let hit = s.cache_hit_rate.unwrap();
    assert!(close(hit, 1_700_000.0 / 2_616_000.0), "{hit}");
    let opus = s
        .cache_rows
        .iter()
        .find(|r| r.model == "claude-opus-4-1")
        .unwrap();
    assert!(close(opus.hit_rate, 0.4) && close(opus.saved, 5.4));

    // Simple requests: e3 on Haiku 4.5 (Haiku 5.5 has no price, so it is not suggested).
    assert_eq!((s.simple_requests, s.requests), (1, 7));
    assert_eq!(s.cheaper.len(), 1);
    let c = &s.cheaper[0];
    assert_eq!(
        (c.model.as_str(), c.target.as_str()),
        ("claude-sonnet-4-5", "claude-haiku-4-5")
    );
    assert!(close(c.actual, 0.0195) && close(c.estimate, 0.0065));
    assert!(close(s.cheaper_saved, 0.013));

    let m = MONTH_DAYS;
    let got: Vec<(RecKind, f64)> = s
        .recommendations
        .iter()
        .map(|r| (r.kind, r.monthly))
        .collect();
    let want = [
        // Opus 4.1 → Opus 4.5 for the same tokens: 9.975 − 3.325.
        (RecKind::CheaperModel, 6.65 * m),
        // Opus 4.1 at 40% hit rate: (0.8 − 0.4) × 1M × 13.5 per 1M.
        (RecKind::LowCacheHit, 5.4 * m),
        // Every request above 60% of a 200k window, shrunk to 20k: e1 (1M, Sonnet cache read
        // 0.3), e2 (1M, Opus 4.1 at 1.5), e4 (301k, 0.3) and e6/e7 (150k, Haiku at 0.1).
        (
            RecKind::Compact,
            (980_000.0 * 0.3 + 980_000.0 * 1.5 + 281_000.0 * 0.3 + 2.0 * 130_000.0 * 0.1) / 1e6 * m,
        ),
        // Sonnet 4.6: 200k 1-hour writes read 0.5× each: 200k × (6 − 3.75) per 1M.
        (RecKind::Rare1hCache, 0.45 * m),
        // Opus 4.6 fast (6×): 5 × 0.075.
        (RecKind::FastMode, 0.375 * m),
    ];
    assert_eq!(got.len(), want.len(), "{got:?}");
    for ((k, v), (wk, wv)) in got.iter().zip(want) {
        assert_eq!(*k, wk);
        assert!(close(*v, wv), "{k:?}: {v} vs {wv}");
    }
    let cm = &s.recommendations[0];
    assert_eq!(cm.target.as_deref(), Some("claude-opus-4-5"));
    assert!(close(cm.value, 3.325 / 9.975));
    assert_eq!(s.recommendations[2].value, 4.0); // sessions s1, s2, s4 and s6
}

#[test]
fn unpriced_models_are_never_suggested() {
    let db = db_with(&events(), "UTC");
    let d = day_number(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
    let s = savings(
        &db.conn,
        &Filters::default(),
        &book(false),
        &AppSettings::default(),
        d,
    )
    .unwrap();
    assert!(s.cheaper.is_empty());
    assert!(s
        .recommendations
        .iter()
        .all(|r| r.kind != RecKind::CheaperModel));
    // Unpriced models still count for the hit rate but save nothing.
    let haiku = s
        .cache_rows
        .iter()
        .find(|r| r.model == "claude-haiku-4-5")
        .unwrap();
    assert!(!haiku.priced && haiku.saved == 0.0);
}

#[test]
fn empty_range_and_monthly_scaling() {
    let db = db_with(&events(), "UTC");
    let d = day_number(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
    // No dates in the filter: from the first day with data to "today", 10 days later.
    let s = savings(
        &db.conn,
        &Filters::default(),
        &book(true),
        &AppSettings::default(),
        d + 9,
    )
    .unwrap();
    assert_eq!(s.days, 10);
    assert!(close(
        s.recommendations[0].monthly,
        6.65 * MONTH_DAYS / 10.0
    ));
    let empty = db_with(&[], "UTC");
    let s = savings(
        &empty.conn,
        &Filters::default(),
        &book(true),
        &AppSettings::default(),
        d,
    )
    .unwrap();
    assert_eq!(
        (s.days, s.cache_hit_rate, s.recommendations.len()),
        (1, None, 0)
    );
}
