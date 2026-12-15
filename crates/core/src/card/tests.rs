use super::*;
use crate::model::{Tokens, UsageEvent};
use crate::testutil;
use crate::tz::day_number;
use chrono::NaiveDate;
use quick_xml::events::Event;
use quick_xml::Reader;

const DAY: i64 = 86_400_000;

fn day(y: i32, m: u32, d: u32) -> i64 {
    day_number(NaiveDate::from_ymd_opt(y, m, d).unwrap())
}

/// A busy synthetic year: deterministic, with gaps, so every heat level appears.
fn sample() -> CardData {
    let today = day(2026, 12, 15);
    let from_day = bucket_start(today, Granularity::Week, true) - (WEEKS - 1) * 7;
    let days = (from_day..=today)
        .map(|d| {
            let x = (d * 7919) % 101;
            if x < 18 {
                0
            } else {
                x * 37_000 + (d % 13) * 5_000
            }
        })
        .collect();
    CardData {
        total_tokens: 1_234_567_890,
        cost_api: 4321.4,
        top_tool: Some("claude_code".into()),
        top_model: Some("claude-sonnet-4-5".into()),
        current_streak: 12,
        longest_streak: 45,
        from_day,
        today,
        week_starts_monday: true,
        days,
    }
}

fn opts(theme: CardTheme, lang: &str) -> CardOptions<'_> {
    CardOptions {
        theme,
        show_cost: true,
        lang,
        currency: "USD",
        currency_rate: 1.0,
    }
}

/// Every element name in the document; panics when it is not well-formed XML.
fn elements(svg: &str) -> Vec<String> {
    let mut r = Reader::from_str(svg);
    r.config_mut().check_end_names = true;
    let mut names = Vec::new();
    let mut depth = 0i32;
    loop {
        match r.read_event().expect("valid XML") {
            Event::Start(e) => {
                depth += 1;
                no_duplicate_attributes(&e);
                names.push(e.name().into_inner().to_string());
            }
            Event::Empty(e) => {
                no_duplicate_attributes(&e);
                names.push(e.name().into_inner().to_string());
            }
            Event::End(_) => depth -= 1,
            Event::Eof => break,
            _ => {}
        }
    }
    assert_eq!(depth, 0, "unbalanced tags");
    names
}

fn no_duplicate_attributes(e: &quick_xml::events::BytesStart) {
    for a in e.attributes().with_checks(true) {
        a.expect("well-formed attribute, no duplicates");
    }
}

fn snapshot(name: &str, svg: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
        std::fs::write(&path, svg).unwrap();
    }
    // A Windows checkout may turn LF into CRLF.
    let want = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\r\n", "\n");
    pretty_assertions::assert_eq!(
        want,
        svg,
        "snapshot {name}; run with UPDATE_SNAPSHOTS=1 to accept"
    );
}

#[test]
fn snapshots_for_each_theme() {
    let d = sample();
    snapshot("card-light.svg", &render(&d, &opts(CardTheme::Light, "en")));
    snapshot("card-dark.svg", &render(&d, &opts(CardTheme::Dark, "en")));
    snapshot("card-auto.svg", &render(&d, &opts(CardTheme::Auto, "en")));
}

#[test]
fn github_safe_in_every_theme_and_language() {
    let d = sample();
    for theme in [CardTheme::Light, CardTheme::Dark, CardTheme::Auto] {
        for lang in i18n::LANGS {
            let svg = render(&d, &opts(theme, lang));
            assert!(
                svg.len() < MAX_BYTES,
                "{theme:?}/{lang}: {} bytes",
                svg.len()
            );
            let names = elements(&svg);
            assert_eq!(names[0], "svg");
            let allowed = ["svg", "title", "style", "rect", "text", "tspan"];
            for n in &names {
                assert!(allowed.contains(&n.as_str()), "{theme:?}/{lang}: <{n}>");
            }
            let lower = svg.to_lowercase();
            for bad in [
                "<script",
                "foreignobject",
                "<image",
                "<use",
                "<a ",
                "href",
                "@import",
                "@font-face",
                "url(",
                "javascript:",
                " on",
            ] {
                assert!(!lower.contains(bad), "{theme:?}/{lang}: contains {bad}");
            }
            // The only URL is the SVG namespace.
            assert_eq!(lower.matches("http").count(), 1);
            let has_style = names.iter().any(|n| n == "style");
            assert_eq!(has_style, theme == CardTheme::Auto, "{theme:?}");
            if theme == CardTheme::Auto {
                assert!(svg.contains("@media (prefers-color-scheme:dark)"));
            }
        }
    }
}

#[test]
fn texts_follow_the_language_and_cost_can_be_hidden() {
    let d = sample();
    let ru = render(&d, &opts(CardTheme::Light, "ru"));
    assert!(ru.contains("Токенов всего") && ru.contains("1,2 млрд") && ru.contains("12<tspan"));
    assert!(ru.contains(">дней</tspan>"), "12 дней");
    assert!(render(&d, &opts(CardTheme::Light, "de")).contains("Längste Serie"));
    assert!(render(&d, &opts(CardTheme::Light, "es")).contains("Racha más larga"));
    let en = render(&d, &opts(CardTheme::Light, "en"));
    assert!(en.contains(">$4,321<"), "{en}");
    assert_eq!(whole_money("ru", "RUB", 90.0, 1000.0), "90\u{a0}000 ₽");
    assert_eq!(whole_money("de", "EUR", 1.0, 1234.6), "1.235 €");
    assert!(en.contains(">Claude<") && en.contains(">claude-sonnet-4-5<"));
    let hidden = render(
        &d,
        &CardOptions {
            show_cost: false,
            ..opts(CardTheme::Light, "en")
        },
    );
    assert!(!hidden.contains("At API prices") && !hidden.contains('$'));
    // One cell per day of the heatmap plus five legend swatches and the frame.
    let rects = elements(&en).iter().filter(|n| *n == "rect").count();
    assert_eq!(rects, d.days.len() + 5 + 1);
    assert_eq!(days_word("ru", 1), "день");
    assert_eq!(days_word("ru", 3), "дня");
    assert_eq!(days_word("ru", 11), "дней");
    assert_eq!(days_word("ru", 22), "дня");
}

#[test]
fn levels_use_quartiles_of_active_days() {
    assert_eq!(levels(&[0, 1, 2, 3, 4, 0, 100]), vec![0, 1, 1, 2, 3, 0, 4]);
    assert_eq!(levels(&[0, 0]), vec![0, 0]);
}

#[test]
fn data_from_the_database() {
    let ev = |d: i64, input: i64, source: &str, model: &str| {
        let mut e = UsageEvent::new(
            source,
            format!("{source}-{d}-{input}"),
            model,
            d * DAY + 3_600_000,
        );
        e.session_id = Some(format!("s{d}"));
        e.tokens = Tokens {
            input,
            ..Default::default()
        };
        e
    };
    let today = day(2026, 12, 15);
    let db = testutil::db_with(
        &[
            ev(today, 100, "codex", "gpt-5"),
            ev(today - 1, 100, "codex", "gpt-5"),
            ev(today - 2, 500, "claude_code", "claude-sonnet-4-5"),
            ev(today - 10, 10, "codex", "gpt-5"),
            ev(today - 11, 10, "codex", "gpt-5"),
            ev(today - 12, 10, "codex", "gpt-5"),
            ev(today - 13, 10, "codex", "gpt-5"),
            // Outside the heatmap, still in the totals.
            ev(today - 500, 1000, "codex", "gpt-5"),
        ],
        "UTC",
    );
    let s = AppSettings::default();
    let d = data(&db.conn, &s, today).unwrap();
    assert_eq!(d.total_tokens, 1740);
    assert_eq!(d.top_tool.as_deref(), Some("codex"));
    assert_eq!(d.top_model.as_deref(), Some("gpt-5"));
    assert_eq!((d.current_streak, d.longest_streak), (3, 4));
    assert_eq!(d.days.len() as i64, today - d.from_day + 1);
    assert!(d.days.len() > 52 * 7 && d.days.len() <= 53 * 7);
    assert_eq!(*d.days.last().unwrap(), 100);
    assert_eq!(d.days.iter().sum::<i64>(), 740);
    // An empty database still renders.
    let empty = testutil::db_with(&[], "UTC");
    let d = data(&empty.conn, &s, today).unwrap();
    assert!(d.top_tool.is_none());
    elements(&render(&d, &opts(CardTheme::Auto, "en")));
}

#[test]
fn snippet_and_save() {
    assert_eq!(
        markdown_snippet("/home/demo/profile/myaistats.svg"),
        "![MyAIStats](myaistats.svg)"
    );
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("sub/card.svg");
    save("<svg/>", &p).unwrap();
    assert_eq!(std::fs::read_to_string(p).unwrap(), "<svg/>");
}
