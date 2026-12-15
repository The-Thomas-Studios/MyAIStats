use super::*;
use crate::model::{Tokens, UsageEvent};
use crate::testutil;
use crate::tz::day_number;
use chrono::NaiveDate;

const DAY: i64 = 86_400_000;
const HOUR: i64 = 3_600_000;

fn day(y: i32, m: u32, d: u32) -> i64 {
    day_number(NaiveDate::from_ymd_opt(y, m, d).unwrap())
}

fn ev(
    d: i64,
    hour: i64,
    input: i64,
    cost: f64,
    session: &str,
    source: &str,
    model: &str,
) -> UsageEvent {
    let mut e = UsageEvent::new(
        source,
        format!("{session}-{d}-{hour}-{input}"),
        model,
        d * DAY + hour * HOUR,
    );
    e.session_id = Some(session.into());
    e.project_path = Some("/home/demo/project-a".into());
    e.tokens = Tokens {
        input,
        output: input / 10,
        ..Default::default()
    };
    e.cost_reported = Some(cost);
    e
}

fn settings() -> AppSettings {
    AppSettings {
        cost_mode: CostMode::Best,
        language: "en".into(),
        ..Default::default()
    }
}

fn utc() -> Bucketer {
    Bucketer::from_name("UTC")
}

/// Week of Monday 2026-12-07 … Sunday 2026-12-13 and the week before.
fn fixture() -> crate::db::Db {
    let w = day(2026, 12, 7);
    let p = w - 7;
    testutil::db_with(
        &[
            // This week: Claude Code on Monday and Tuesday, Codex on Friday.
            ev(w, 10, 1000, 1.0, "a", "claude_code", "claude-sonnet-4-5"),
            ev(w, 11, 2000, 2.0, "a", "claude_code", "claude-sonnet-4-5"),
            ev(w + 1, 9, 3000, 3.0, "b", "claude_code", "claude-sonnet-4-5"),
            ev(w + 4, 15, 4000, 4.0, "c", "codex", "gpt-5"),
            // Week before: one Claude Code session.
            ev(
                p + 2,
                10,
                5000,
                2.5,
                "d",
                "claude_code",
                "claude-sonnet-4-5",
            ),
            // The week after is not part of the report.
            ev(w + 7, 10, 9000, 9.0, "e", "codex", "gpt-5"),
        ],
        "UTC",
    )
}

#[test]
fn week_ids_follow_iso_weeks() {
    assert_eq!(week_id(day(2026, 12, 7)), "2026-W50");
    assert_eq!(week_id(day(2024, 12, 30)), "2025-W01");
    // A Sunday-first week (Sun 2026-12-13 … Sat 12-19) is named by its Thursday.
    assert_eq!(week_id(day(2026, 12, 13)), "2026-W51");
    assert_eq!(file_names("2026-W50").0, "MyAIStats-week-2026-W50.md");
    assert_eq!(file_names("2026-W50").1, "MyAIStats-week-2026-W50.html");
}

#[test]
fn fixed_week_has_the_expected_numbers() {
    let db = fixture();
    let s = settings();
    let prices = PriceBook::new(Vec::new(), Vec::new());
    let r = build(&db.conn, &s, &prices, &utc(), day(2026, 12, 7), 0).unwrap();
    assert_eq!(r.week, "2026-W50");
    assert_eq!(
        (r.from_day, r.to_day),
        (day(2026, 12, 7), day(2026, 12, 13))
    );
    // 10 000 input + 1 000 output.
    assert_eq!(r.tokens, 11_000);
    assert!((r.cost - 10.0).abs() < 1e-9);
    assert_eq!(r.sessions, 3);
    assert_eq!(r.prev_tokens, 5_500);
    assert!((r.prev_cost - 2.5).abs() < 1e-9);
    assert_eq!(r.prev_sessions, 1);
    // Session "a" lasts one hour; "b" and "c" are single requests.
    assert_eq!(r.daily_tokens, vec![3_300, 3_300, 0, 0, 4_400, 0, 0]);
    assert_eq!(r.prev_daily_tokens, vec![0, 0, 5_500, 0, 0, 0, 0]);
    assert_eq!(r.tools.len(), 2);
    assert_eq!(r.tools[0].id, "claude_code");
    assert_eq!(r.tools[0].tokens, 6_600);
    assert_eq!(r.tools[0].prev_tokens, 5_500);
    assert_eq!(r.tools[1].id, "codex");
    assert_eq!(r.tools[1].prev_tokens, 0);
    assert_eq!(r.models[0].id, "claude-sonnet-4-5");
    let big = r.biggest_session.unwrap();
    assert_eq!(big.tokens, 4_400);
    assert_eq!(big.source, "codex");
    assert!(r.feature.is_none(), "the git link is off");
}

#[test]
fn rendered_numbers_match_and_changes_are_signed() {
    let db = fixture();
    let s = settings();
    let prices = PriceBook::new(Vec::new(), Vec::new());
    let r = build(&db.conn, &s, &prices, &utc(), day(2026, 12, 7), 0).unwrap();
    let md = markdown(&r, &s, "en");
    assert!(md.starts_with("# MyAIStats weekly report 2026-W50\n"));
    assert!(md.contains("2026-12-07 – 2026-12-13"));
    assert!(md.contains("| Tokens | 11K | 5.5K | +100% |"), "{md}");
    assert!(md.contains("| Cost | $10.00 | $2.50 | +300% |"), "{md}");
    assert!(md.contains("| Sessions | 3 | 1 | +200% |"), "{md}");
    assert!(md.contains("| Claude | 6.6K | $6.00 | +20% |"), "{md}");
    assert!(md.contains("| Codex | 4.4K | $4.00 | new |"), "{md}");
    assert_eq!(render::change("en", 50.0, 100.0), "−50%");
    assert_eq!(render::change("de", 150.0, 100.0), "+50 %");
    assert_eq!(render::change("en", 0.0, 0.0), "—");
}

#[test]
fn due_weeks_follow_the_configured_day_and_hour() {
    let s = settings(); // Monday weeks, Sunday 20:00
    let none = |_: &str| false;
    let sun = day(2026, 12, 20);
    let first = Some(day(2020, 1, 1));
    // Sunday 19:00: the current week is not due yet.
    let w = due_weeks(&s, sun, 19, first, &none);
    assert_eq!(w.last(), Some(&day(2026, 12, 7)));
    assert_eq!(w.len(), MAX_CATCH_UP);
    // 20:00: it is.
    let w = due_weeks(&s, sun, 20, first, &none);
    assert_eq!(
        w,
        vec![
            day(2026, 11, 23),
            day(2026, 11, 30),
            day(2026, 12, 7),
            day(2026, 12, 14)
        ]
    );
    // Sunday-first weeks end on Saturday; their report comes the next day at 20:00.
    let sunday_weeks = AppSettings {
        week_starts_monday: false,
        ..settings()
    };
    let w = due_weeks(&sunday_weeks, sun, 20, first, &none);
    assert_eq!(w.last(), Some(&day(2026, 12, 13)));
    // Friday 09:00 report day.
    let friday = AppSettings {
        report_day: 4,
        report_hour: 9,
        ..settings()
    };
    let w = due_weeks(&friday, day(2026, 12, 18), 9, first, &none);
    assert_eq!(w.last(), Some(&day(2026, 12, 7)));
    // Nothing before the first data.
    let w = due_weeks(&s, sun, 20, Some(day(2026, 12, 9)), &none);
    assert_eq!(w, vec![day(2026, 12, 7), day(2026, 12, 14)]);
    assert!(due_weeks(&s, sun, 20, None, &none).is_empty());
}

#[test]
fn catch_up_builds_exactly_the_missed_weeks() {
    let db = fixture();
    let s = settings();
    let prices = PriceBook::new(Vec::new(), Vec::new());
    let b = utc();
    // Pretend the week of 2026-11-30 was already built.
    let r = build(&db.conn, &s, &prices, &b, day(2026, 11, 30), 0).unwrap();
    store(&db.conn, &r).unwrap();
    // The app opens on Tuesday 2026-12-22 10:00: due are the weeks of 11-23 (before the first
    // data, skipped), 11-30 (stored), 12-07 and 12-14.
    let now = day(2026, 12, 22) * DAY + 10 * HOUR;
    let built = catch_up(&db.conn, &s, &prices, &b, now).unwrap();
    assert_eq!(built, vec!["2026-W50".to_string(), "2026-W51".to_string()]);
    assert!(catch_up(&db.conn, &s, &prices, &b, now).unwrap().is_empty());
    let all = list(&db.conn).unwrap();
    assert_eq!(
        all.iter().map(|r| r.week.as_str()).collect::<Vec<_>>(),
        vec!["2026-W51", "2026-W50", "2026-W49"]
    );
    assert_eq!(get(&db.conn, "2026-W50").unwrap().unwrap().tokens, 11_000);
    assert_eq!(recent(&db.conn, now).unwrap()[0].week, "2026-W51");
    // Turned off: nothing.
    let off = AppSettings {
        weekly_report: false,
        ..settings()
    };
    let later = now + 14 * DAY;
    assert!(catch_up(&db.conn, &off, &prices, &b, later)
        .unwrap()
        .is_empty());
}

#[test]
fn files_are_written_in_all_four_languages() {
    let db = fixture();
    let prices = PriceBook::new(Vec::new(), Vec::new());
    let r = build(&db.conn, &settings(), &prices, &utc(), day(2026, 12, 7), 0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for (lang, heading) in [
        ("en", "MyAIStats weekly report"),
        ("ru", "Недельный отчёт MyAIStats"),
        ("de", "MyAIStats-Wochenbericht"),
        ("es", "Informe semanal de MyAIStats"),
    ] {
        let s = AppSettings {
            language: lang.into(),
            ..settings()
        };
        let sub = dir.path().join(lang);
        let (md, html_path) = write_files(&r, &s, lang, &sub).unwrap();
        assert_eq!(md.file_name().unwrap(), "MyAIStats-week-2026-W50.md");
        let md = std::fs::read_to_string(md).unwrap();
        assert!(
            md.starts_with(&format!("# {heading} 2026-W50")),
            "{lang}: {md}"
        );
        let h = std::fs::read_to_string(html_path).unwrap();
        assert!(h.starts_with("<!DOCTYPE html>"));
        assert!(h.contains(&format!("<html lang=\"{lang}\">")));
        assert!(h.contains(heading));
        assert!(h.contains("<svg"));
        // Self-contained: no scripts, no external resources.
        let without_ns = h.replace("xmlns=\"http://www.w3.org/2000/svg\"", "");
        assert!(!h.contains("<script") && !h.contains("<link") && !h.contains("<img"));
        assert!(
            !without_ns.contains("http://") && !without_ns.contains("https://"),
            "{lang}"
        );
    }
}

#[test]
fn every_text_has_four_languages() {
    for (key, v) in text::keys() {
        assert!(v.iter().all(|s| !s.trim().is_empty()), "{key}");
    }
}

#[test]
fn hidden_project_names_are_masked() {
    let db = fixture();
    let s = AppSettings {
        export_hide_projects: true,
        ..settings()
    };
    let prices = PriceBook::new(Vec::new(), Vec::new());
    let r = build(&db.conn, &s, &prices, &utc(), day(2026, 12, 7), 0).unwrap();
    assert_eq!(
        r.biggest_session.unwrap().project.as_deref(),
        Some("Project A")
    );
}
