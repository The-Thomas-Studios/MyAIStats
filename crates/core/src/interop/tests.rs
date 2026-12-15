use super::*;
use crate::db::Db;
use crate::model::{Tokens, UsageEvent};
use crate::query::{CostMode, Filters};
use crate::testutil;
use crate::tz::{day_number, Bucketer};
use chrono::NaiveDate;

fn fixture(name: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/interop")
        .join(name);
    std::fs::read_to_string(p).unwrap()
}

fn utc() -> Bucketer {
    Bucketer::from_name("UTC")
}

fn parsed(name: &str) -> Parsed {
    parse_text(&fixture(name), &utc(), &ParseOptions::default()).unwrap()
}

fn sums(p: &Parsed) -> (i64, f64) {
    (
        p.rows.iter().map(AggRow::tokens).sum(),
        p.rows.iter().map(|r| r.cost).sum(),
    )
}

fn day(y: i32, m: u32, d: u32) -> i64 {
    day_number(NaiveDate::from_ymd_opt(y, m, d).unwrap())
}

/// Totals that count in the dashboards.
fn rollup_totals(db: &Db) -> (i64, f64) {
    db.conn
        .query_row(
            "SELECT COALESCE(sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h), 0),
                COALESCE(sum(cost_best), 0) FROM daily_rollup",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

fn import_into(db: &mut Db, p: &Parsed, name: &str) -> ImportPreview {
    let tx = db.transaction().unwrap();
    let out = import(&tx, p, name, 1).unwrap();
    tx.commit().unwrap();
    out
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn ev(source: &str, id: &str, session: &str, ts: i64, input: i64, cost: f64) -> UsageEvent {
    let mut e = UsageEvent::new(source, id.to_string(), "claude-sonnet-4-20250514", ts);
    e.session_id = Some(session.into());
    e.project_path = Some("/home/demo/project-a".into());
    e.tokens = Tokens {
        input,
        output: 10,
        ..Default::default()
    };
    e.cost_reported = Some(cost);
    e
}

fn ms(y: i32, m: u32, d: u32, h: u32) -> i64 {
    NaiveDate::from_ymd_opt(y, m, d)
        .unwrap()
        .and_hms_opt(h, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis()
}

#[test]
fn every_fixture_parses_with_the_files_own_totals() {
    for name in [
        "ccusage-daily.json",
        "ccusage-monthly.json",
        "ccusage-session.json",
        "ccusage-daily-instances.json",
        "ccusage-codex-daily.json",
        "ccusage-all-daily-by-agent.json",
        "ccusage-all-session.json",
        "tokscale-graph.json",
        "tokscale-models.json",
    ] {
        let p = parsed(name);
        let (tokens, cost) = sums(&p);
        assert_eq!(Some(tokens), p.file_tokens, "{name}: tokens");
        assert!(
            close(cost, p.file_cost.unwrap()),
            "{name}: cost {cost} vs {:?}",
            p.file_cost
        );
    }
}

#[test]
fn exact_totals_of_each_format() {
    let p = parsed("ccusage-daily.json");
    assert_eq!(p.origin, Some(Origin::Ccusage));
    assert_eq!(p.format, "ccusage daily");
    assert_eq!(p.file_tokens, Some(sums(&p).0));
    // 2025-12-30: three models, 1h cache writes split out of cacheCreationTokens.
    let d = day(2025, 12, 30);
    let opus = p
        .rows
        .iter()
        .find(|r| r.day == Some(d) && r.model == "claude-opus-4-20250514")
        .unwrap();
    assert_eq!(opus.source, "claude_code");
    assert_eq!(
        (
            opus.input,
            opus.output,
            opus.cache_read,
            opus.cache_write_5m,
            opus.cache_write_1h
        ),
        (500, 800, 9000, 200, 400)
    );
    assert!(close(opus.cost, 0.09675));
    let day_tokens: i64 = p
        .rows
        .iter()
        .filter(|r| r.day == Some(d))
        .map(AggRow::tokens)
        .sum();
    assert_eq!(day_tokens, 16570);

    // Codex: reasoning is part of output; the item's cost is spread over its models.
    let p = parsed("ccusage-codex-daily.json");
    assert!(p.rows.iter().all(|r| r.source == "codex"));
    assert_eq!(sums(&p).0, 598_494);
    assert!(close(sums(&p).1, 0.69656925));
    let g55 = p
        .rows
        .iter()
        .find(|r| r.day == Some(d) && r.model == "gpt-5.5")
        .unwrap();
    assert_eq!(
        (g55.input, g55.output, g55.reasoning, g55.cache_read),
        (1800, 350, 50, 1200)
    );

    let p = parsed("tokscale-monthly.json");
    assert_eq!(p.format, "tokscale monthly");
    assert_eq!(sums(&p).0, 32_820);
    assert!(close(sums(&p).1, 0.03235));
    assert!(p
        .rows
        .iter()
        .all(|r| r.source == UNKNOWN_TOOL && r.kind == Some(Kind::Monthly)));
    assert_eq!(p.rows[0].day, Some(day(2024, 6, 1)));

    let p = parsed("tokscale-sessions.json");
    assert_eq!(sums(&p).0, 20_990);
    assert!(close(sums(&p).1, 0.02243));
    assert_eq!(p.rows[0].source, "claude_code");
    assert_eq!(p.rows[0].day, Some(day(2025, 1, 1)));
    assert_eq!(p.rows[0].project_path, "/home/demo/project-a");

    let p = parsed("tokscale-graph.json");
    assert_eq!(sums(&p).0, 691_257_397);
    assert!(p.rows.iter().any(|r| r.source == "opencode"));

    let p = parsed("tokscale-models.json");
    assert!(p
        .rows
        .iter()
        .all(|r| r.kind == Some(Kind::Undated) && r.day.is_none()));
    assert_eq!(sums(&p).0, 5500 + 1490 + 59_000 + 3000 + 250);
}

#[test]
fn combined_reports_keep_each_tool() {
    let p = parsed("ccusage-all-daily-by-agent.json");
    assert!(p.format.ends_with("--by-agent"));
    let d = day(2025, 12, 27);
    let tools: std::collections::BTreeSet<&str> = p
        .rows
        .iter()
        .filter(|r| r.day == Some(d))
        .map(|r| r.source.as_str())
        .collect();
    for t in [
        "claude_code",
        "codex",
        "cline",
        "kilo_cli",
        "pi",
        "openclaw",
        "amp",
    ] {
        assert!(tools.contains(t), "{t} missing in {tools:?}");
    }
    assert!(!tools.contains(UNKNOWN_TOOL));
    // `[pi] gpt-5` is the model gpt-5 of the tool pi.
    assert!(p
        .rows
        .iter()
        .any(|r| r.source == "pi" && r.model == "gpt-5"));

    let p = parsed("ccusage-all-session.json");
    let s = p
        .rows
        .iter()
        .find(|r| r.session_id == "sess-beta-legacy")
        .unwrap();
    assert_eq!(s.source, "pi");
    assert_eq!(s.project_path, "--home-demo-project-b--");
    assert_eq!(s.end_ts, Some(ms(2026, 1, 2, 10) + 20 * 60_000));
}

#[test]
fn single_tool_reports_use_the_chosen_tool() {
    let opts = ParseOptions {
        tool: Some("cline".into()),
    };
    let p = parse_text(&fixture("ccusage-daily.json"), &utc(), &opts).unwrap();
    assert!(p.rows.iter().all(|r| r.source == "cline"));
}

#[test]
fn tool_names_map_to_source_ids() {
    assert_eq!(tool_id("claude"), "claude_code");
    assert_eq!(tool_id("roocode"), "roo_code");
    assert_eq!(tool_id("kilocode"), "kilo_code");
    assert_eq!(tool_id("kilo"), "kilo_cli");
    assert_eq!(tool_id("Codex"), "codex");
    assert_eq!(tool_id("all"), UNKNOWN_TOOL);
    assert_eq!(tool_id("some-new-tool"), "some_new_tool");
}

#[test]
fn importing_the_same_file_twice_adds_nothing() {
    let mut db = Db::open_in_memory().unwrap();
    let p = parsed("ccusage-daily.json");
    let first = import_into(&mut db, &p, "ccusage-daily.json");
    assert_eq!(first.added.rows, p.rows.len() as i64);
    assert_eq!(first.duplicate.rows, 0);
    let (tokens, cost) = rollup_totals(&db);
    assert_eq!(tokens, p.file_tokens.unwrap());
    assert!(close(cost, p.file_cost.unwrap()));

    let again = preview(&db.conn, &p).unwrap();
    assert_eq!(again.duplicate.rows, p.rows.len() as i64);
    assert_eq!(again.added, Sums::default());
    import_into(&mut db, &p, "ccusage-daily.json");
    assert_eq!(rollup_totals(&db).0, tokens);
    assert_eq!(batches(&db.conn).unwrap().len(), 1);
    let rows: i64 = db
        .conn
        .query_row("SELECT count(*) FROM imported_aggregate", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, p.rows.len() as i64);
}

#[test]
fn a_day_with_raw_data_is_not_double_counted() {
    // Raw Claude Code usage on 2025-12-30 (the busiest day of the fixture).
    let raw = [
        ev("claude_code", "r1", "raw-1", ms(2025, 12, 30, 9), 1000, 1.0),
        ev(
            "claude_code",
            "r2",
            "raw-1",
            ms(2025, 12, 30, 10),
            2000,
            2.0,
        ),
    ];
    let mut db = testutil::db_with(&raw, "UTC");
    let raw_totals = rollup_totals(&db);
    let p = parsed("ccusage-daily.json");
    let d = day(2025, 12, 30);
    let covered: Vec<&AggRow> = p.rows.iter().filter(|r| r.day == Some(d)).collect();
    let covered_tokens: i64 = covered.iter().map(|r| r.tokens()).sum();

    let pre = preview(&db.conn, &p).unwrap();
    assert_eq!(pre.covered.rows, covered.len() as i64);
    assert_eq!(pre.covered.tokens, covered_tokens);
    assert_eq!(pre.added.tokens, p.file_tokens.unwrap() - covered_tokens);

    import_into(&mut db, &p, "ccusage-daily.json");
    let (tokens, _) = rollup_totals(&db);
    assert_eq!(
        tokens,
        raw_totals.0 + p.file_tokens.unwrap() - covered_tokens
    );
    // The covered day keeps only the raw numbers.
    let on_day: i64 = db
        .conn
        .query_row(
            "SELECT sum(input + output) FROM daily_rollup WHERE day = ?1",
            [d],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(on_day, 3020);

    // Raw data that arrives after the import takes over that day too.
    let d31 = day(2025, 12, 31);
    let d31_tokens: i64 = p
        .rows
        .iter()
        .filter(|r| r.day == Some(d31))
        .map(AggRow::tokens)
        .sum();
    testutil::insert(
        &mut db,
        &[ev(
            "claude_code",
            "r3",
            "raw-2",
            ms(2025, 12, 31, 9),
            500,
            0.5,
        )],
        "UTC",
    );
    assert_eq!(rollup_totals(&db).0, tokens - d31_tokens + 510);
}

#[test]
fn other_tools_do_not_cover_a_day() {
    let raw = [ev("codex", "r1", "raw-1", ms(2025, 12, 30, 9), 1000, 1.0)];
    let mut db = testutil::db_with(&raw, "UTC");
    let p = parsed("ccusage-daily.json");
    let pre = import_into(&mut db, &p, "ccusage-daily.json");
    assert_eq!(pre.covered.rows, 0);
    assert_eq!(rollup_totals(&db).0, 1010 + p.file_tokens.unwrap());
}

#[test]
fn overlapping_files_count_once() {
    let mut db = Db::open_in_memory().unwrap();
    let daily = parsed("ccusage-daily.json");
    import_into(&mut db, &daily, "ccusage-daily.json");
    // The same days by project: another file, the same usage.
    let inst = parsed("ccusage-daily-instances.json");
    let pre = import_into(&mut db, &inst, "ccusage-daily-instances.json");
    assert_eq!(pre.added.rows, 0);
    assert_eq!(pre.overlap.rows, inst.rows.len() as i64);
    assert_eq!(rollup_totals(&db).0, daily.file_tokens.unwrap());
    // Months that already have days are not added again.
    let monthly = parsed("ccusage-monthly.json");
    let pre = import_into(&mut db, &monthly, "ccusage-monthly.json");
    assert_eq!(pre.added.rows, 0);
    assert_eq!(rollup_totals(&db).0, daily.file_tokens.unwrap());

    // Removing the first file hands its days to the next one.
    let first = batches(&db.conn).unwrap().last().unwrap().id;
    let tx = db.transaction().unwrap();
    remove(&tx, first).unwrap();
    tx.commit().unwrap();
    assert_eq!(rollup_totals(&db).0, inst.file_tokens.unwrap());
}

#[test]
fn monthly_rows_fill_only_empty_months() {
    let mut db = Db::open_in_memory().unwrap();
    let p = parsed("tokscale-monthly.json");
    let pre = import_into(&mut db, &p, "tokscale-monthly.json");
    assert_eq!(pre.added.rows, 2);
    assert_eq!(rollup_totals(&db).0, 32_820);
    let jan: i64 = db
        .conn
        .query_row(
            "SELECT count(*) FROM daily_rollup WHERE day = ?1 AND hour = -1 AND machine = ?2",
            rusqlite::params![day(2025, 1, 1), MACHINE],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(jan, 1);
    // Raw data of any tool in January 2025 covers that Tokscale month (it names no tool).
    testutil::insert(
        &mut db,
        &[ev("codex", "r1", "raw-1", ms(2025, 1, 20, 9), 100, 0.1)],
        "UTC",
    );
    assert_eq!(rollup_totals(&db).0, 1000 + 500 + 20_000 + 1500 + 110);
}

#[test]
fn imported_sessions_are_listed_unless_raw_exists() {
    let raw = [ev(
        "claude_code",
        "r1",
        "sess-beta-1",
        ms(2026, 1, 2, 9),
        100,
        0.1,
    )];
    let mut db = testutil::db_with(&raw, "UTC");
    let p = parsed("ccusage-session.json");
    let pre = import_into(&mut db, &p, "ccusage-session.json");
    assert!(pre.covered.rows > 0);
    let (machine, events): (String, i64) = db
        .conn
        .query_row(
            "SELECT machine, events FROM session WHERE session_id = 'sess-beta-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((machine.as_str(), events), ("", 1));
    let imported: i64 = db
        .conn
        .query_row(
            "SELECT count(*) FROM session WHERE machine = ?1",
            [MACHINE],
            |r| r.get(0),
        )
        .unwrap();
    let ids: std::collections::BTreeSet<&str> =
        p.rows.iter().map(|r| r.session_id.as_str()).collect();
    assert_eq!(imported, ids.len() as i64 - 1);
    // Imported sessions are searchable like others.
    let n: i64 = db
        .conn
        .query_row("SELECT count(*) FROM session_key", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, ids.len() as i64);
}

#[test]
fn undated_rows_are_kept_but_never_placed() {
    let mut db = Db::open_in_memory().unwrap();
    let p = parsed("tokscale-models.json");
    let pre = import_into(&mut db, &p, "tokscale-models.json");
    assert_eq!(pre.undated.rows, 3);
    assert_eq!(pre.added.rows, 0);
    assert_eq!(rollup_totals(&db).0, 0);
    let b = &batches(&db.conn).unwrap()[0];
    assert_eq!(b.undated.tokens, sums(&p).0);
    assert_eq!(b.origin, Origin::Tokscale);
}

#[test]
fn exports_reimport_with_the_same_totals() {
    let raw = [
        ev("claude_code", "r1", "raw-1", ms(2026, 2, 3, 9), 1000, 1.25),
        ev("codex", "r2", "raw-2", ms(2026, 2, 4, 9), 2000, 0.5),
    ];
    let mut db = testutil::db_with(&raw, "UTC");
    import_into(&mut db, &parsed("ccusage-daily.json"), "a");
    import_into(&mut db, &parsed("ccusage-codex-daily.json"), "b");
    import_into(&mut db, &parsed("tokscale-sessions.json"), "c");
    let (tokens, cost) = rollup_totals(&db);
    assert!(tokens > 0);
    let f = Filters::default();
    for fmt in [
        ExportFormat::CcusageDaily,
        ExportFormat::CcusageMonthly,
        ExportFormat::TokscaleGraph,
        ExportFormat::TokscaleMonthly,
    ] {
        let text = export(&db.conn, fmt, &f, CostMode::Best, false, 0).unwrap();
        let p = parse_text(&text, &utc(), &ParseOptions::default()).unwrap();
        let mut fresh = Db::open_in_memory().unwrap();
        import_into(&mut fresh, &p, fmt.file_name());
        let (t2, c2) = rollup_totals(&fresh);
        assert_eq!(t2, tokens, "{fmt:?}");
        assert!(close(c2, cost), "{fmt:?}: {c2} vs {cost}");
    }
    // Per tool, too: ccusage daily keeps tools apart through `[tool] model` labels.
    let text = export(
        &db.conn,
        ExportFormat::CcusageDaily,
        &f,
        CostMode::Best,
        false,
        0,
    )
    .unwrap();
    let p = parse_text(&text, &utc(), &ParseOptions::default()).unwrap();
    let codex: i64 = p
        .rows
        .iter()
        .filter(|r| r.source == "codex")
        .map(AggRow::tokens)
        .sum();
    let want: i64 = db
        .conn
        .query_row(
            "SELECT sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h)
             FROM daily_rollup WHERE source = 'codex'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(codex, want);

    // Models: undated, so compared with the file's own totals.
    let text = export(
        &db.conn,
        ExportFormat::TokscaleModels,
        &f,
        CostMode::Best,
        false,
        0,
    )
    .unwrap();
    let p = parse_text(&text, &utc(), &ParseOptions::default()).unwrap();
    assert_eq!(sums(&p).0, tokens);
    assert_eq!(p.file_tokens, Some(tokens));

    // Sessions: every session, raw and imported.
    let text = export(
        &db.conn,
        ExportFormat::CcusageSession,
        &f,
        CostMode::Best,
        true,
        0,
    )
    .unwrap();
    let p = parse_text(&text, &utc(), &ParseOptions::default()).unwrap();
    let want: i64 = db
        .conn
        .query_row("SELECT sum(total_tokens) FROM session", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sums(&p).0, want);
    assert!(!text.contains("/home/demo"), "projects are masked");
}

#[test]
fn custom_pricing_becomes_price_overrides() {
    let p = parsed("tokscale-pricing.json");
    assert_eq!(p.format, "tokscale custom pricing");
    assert!(p.rows.is_empty());
    let get = |k: &str| p.prices.iter().find(|(n, _)| n == k).unwrap().1.clone();
    let s = get("claude-sonnet-4");
    assert!(close(s.input * 1e6, 3.0));
    assert!(close(s.output * 1e6, 15.0));
    assert!(close(s.cache_read.unwrap() * 1e6, 0.3));
    assert!(close(s.cache_write.unwrap() * 1e6, 3.75));
    assert!(close(s.cache_write_1h.unwrap() * 1e6, 6.0));
    let tier = s.tier.unwrap();
    assert_eq!(tier.threshold, 200_000);
    assert!(close(tier.input.unwrap() * 1e6, 6.0));
    let local = get("demo-local-model");
    assert!(close(local.input, 1e-7));
    let vertex = get("vertex/claude-sonnet-4");
    assert_eq!(vertex.provider.as_deref(), Some("vertex"));
    assert!(close(vertex.input * 1e6, 2.0));
}

#[test]
fn unknown_files_are_refused() {
    let b = utc();
    let o = ParseOptions::default();
    assert!(parse_text("not json", &b, &o).is_err());
    assert!(parse_text("[1, 2]", &b, &o).is_err());
    assert!(parse_text(r#"{"hello": 1}"#, &b, &o).is_err());
    assert!(parse_text(r#"{"weekly": []}"#, &b, &o)
        .unwrap_err()
        .to_string()
        .contains("weekly"));
}

#[test]
fn imported_rows_have_no_hour_and_a_weekday() {
    let mut db = Db::open_in_memory().unwrap();
    import_into(&mut db, &parsed("ccusage-daily.json"), "a");
    let (hour, dow): (i64, i64) = db
        .conn
        .query_row(
            "SELECT hour, dow FROM daily_rollup WHERE day = ?1 LIMIT 1",
            [day(2025, 12, 30)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    // 2025-12-30 is a Tuesday (Monday = 0).
    assert_eq!((hour, dow), (-1, 1));
}
