use super::*;
use crate::model::{Tokens, UsageEvent};
use crate::testutil;
use crate::tz::day_number;
use chrono::NaiveDate;

const DAY: i64 = 86_400_000;

fn day(y: i32, m: u32, d: u32) -> i64 {
    day_number(NaiveDate::from_ymd_opt(y, m, d).unwrap())
}

fn ev(d: i64, hour: i64, input: i64, session: &str, source: &str, project: &str) -> UsageEvent {
    let mut e = UsageEvent::new(
        source,
        format!("{session}-{d}-{hour}"),
        "claude-sonnet-4-5",
        d * DAY + hour * 3_600_000,
    );
    e.session_id = Some(session.into());
    e.project_path = Some(format!("/home/demo/{project}"));
    e.tokens = Tokens {
        input,
        output: 10,
        ..Default::default()
    };
    e
}

fn sample() -> crate::db::Db {
    testutil::db_with(
        &[
            ev(day(2025, 3, 1), 9, 100, "s1", "claude_code", "project-a"),
            ev(day(2025, 3, 1), 10, 200, "s1", "claude_code", "project-a"),
            ev(day(2025, 3, 2), 9, 5000, "s2", "codex", "project-b"),
            ev(
                day(2025, 3, 5),
                9,
                7,
                "s3",
                "codex",
                "project-c, \"quoted\"",
            ),
        ],
        "UTC",
    )
}

fn run(db: &crate::db::Db, d: Dataset, fmt: DataFormat, f: &Filters, hide: bool) -> (i64, String) {
    let mut buf = Vec::new();
    let n = export(&db.conn, d, fmt, f, hide, &mut buf).unwrap();
    (n, String::from_utf8(buf).unwrap())
}

#[test]
fn events_csv_has_header_iso_times_and_escaping() {
    let db = sample();
    let (n, csv) = run(
        &db,
        Dataset::Events,
        DataFormat::Csv,
        &Filters::default(),
        false,
    );
    assert_eq!(n, 4);
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines.len(), 5);
    assert!(
        lines[0].starts_with("time,day,hour,source,machine,session_id,project,project_path,model,")
    );
    assert!(
        lines[1].starts_with(
            "2025-03-01T09:00:00.000Z,2025-03-01,9,claude_code,,s1,project-a,/home/demo/project-a,"
        ),
        "{}",
        lines[1]
    );
    assert!(
        lines[4].contains(r#""project-c, ""quoted""""#),
        "{}",
        lines[4]
    );
    // input 100 + output 10.
    assert!(lines[1].contains(",100,10,0,0,0,0,110,"), "{}", lines[1]);
}

#[test]
fn filters_are_respected_for_every_dataset() {
    let db = sample();
    let f = Filters {
        sources: vec!["codex".into()],
        from_day: Some(day(2025, 3, 2)),
        ..Default::default()
    };
    assert_eq!(run(&db, Dataset::Events, DataFormat::Csv, &f, false).0, 2);
    assert_eq!(run(&db, Dataset::Sessions, DataFormat::Csv, &f, false).0, 2);
    assert_eq!(run(&db, Dataset::Daily, DataFormat::Csv, &f, false).0, 2);
    let f = Filters {
        projects: vec!["project-a".into()],
        ..Default::default()
    };
    assert_eq!(run(&db, Dataset::Events, DataFormat::Csv, &f, false).0, 2);
    assert_eq!(run(&db, Dataset::Sessions, DataFormat::Csv, &f, false).0, 1);
}

#[test]
fn json_is_an_array_with_numbers_and_masked_projects() {
    let db = sample();
    let (n, text) = run(
        &db,
        Dataset::Sessions,
        DataFormat::Json,
        &Filters::default(),
        true,
    );
    assert_eq!(n, 3);
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let rows = v.as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["source"], "claude_code");
    assert_eq!(rows[0]["total"], 320);
    assert_eq!(rows[0]["start"], "2025-03-01T09:00:00.000Z");
    // Masks follow first use: project-a was used first, so it is "Project A".
    assert_eq!(rows[0]["project"], "Project A");
    assert_eq!(rows[1]["project"], "Project B");
    assert_eq!(rows[1]["project_path"], "Project B");
    assert!(!text.contains("/home/demo"));
    let none = Filters {
        sources: vec!["none".into()],
        ..Default::default()
    };
    let (_, empty) = run(&db, Dataset::Events, DataFormat::Json, &none, false);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&empty).unwrap(),
        serde_json::json!([])
    );
}

#[test]
fn project_letters_continue_after_z() {
    assert_eq!(project_letter(0), "Project A");
    assert_eq!(project_letter(25), "Project Z");
    assert_eq!(project_letter(26), "Project AA");
    assert_eq!(project_letter(27), "Project AB");
}

#[test]
fn backup_restore_round_trip_and_wipe() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.db");
    let mut db = crate::db::Db::open(&path).unwrap();
    testutil::insert(
        &mut db,
        &[ev(
            day(2025, 3, 1),
            9,
            100,
            "s1",
            "claude_code",
            "project-a",
        )],
        "UTC",
    );
    let count = |c: &Connection| {
        c.query_row("SELECT count(*) FROM usage_event", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };

    let b = dir.path().join("backups").join(backup_name(0));
    backup(&db.conn, &b).unwrap();
    assert!(backup(&db.conn, &b).is_err(), "never overwrites");
    validate_backup(&b).unwrap();

    testutil::insert(
        &mut db,
        &[ev(day(2025, 3, 2), 9, 100, "s2", "codex", "project-b")],
        "UTC",
    );
    assert_eq!(count(&db.conn), 2);
    restore(&mut db.conn, &b).unwrap();
    assert_eq!(count(&db.conn), 1);
    // A second connection (the reader) sees the restored content.
    let reader = crate::db::Db::open(&path).unwrap();
    assert_eq!(count(&reader.conn), 1);
    drop(reader);

    wipe_database(&db.conn).unwrap();
    assert_eq!(count(&db.conn), 0);
    let rollups: i64 = db
        .conn
        .query_row("SELECT count(*) FROM daily_rollup", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rollups, 0);
    // The search index still works after the wipe.
    db.conn
        .query_row(
            "SELECT count(*) FROM session_fts WHERE session_fts MATCH 'x'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap();

    let junk = dir.path().join("junk.db");
    std::fs::write(&junk, b"not a database").unwrap();
    assert!(validate_backup(&junk).is_err());
    assert!(restore(&mut db.conn, &junk).is_err());
}

#[test]
fn limit_windows_and_resets_export_as_csv() {
    let mut db = sample();
    let at = day(2025, 3, 2) * DAY + 3_600_000;
    let snap = |at: i64, used: f64, tool: &str| crate::model::LimitSnapshot {
        tool: tool.into(),
        window: "5h".into(),
        used_percent: Some(used),
        window_minutes: Some(300),
        resets_at: Some(at + 3_600_000),
        observed_at: at,
        is_estimate: false,
        origin: "claude_statusline".into(),
        plan: None,
    };
    let tx = db.transaction().unwrap();
    crate::db::Db::insert_limits(
        &tx,
        &[snap(at, 40.0, "claude_code"), snap(at, 10.0, "codex")],
    )
    .unwrap();
    tx.commit().unwrap();
    db.conn
        .execute(
            "INSERT INTO limit_reset(tool, window, kind, at, used_before, used_after, value_usd)
             VALUES('claude_code', '5h', 'unscheduled', ?1, 40, 1, 2.5)",
            [at + 600_000],
        )
        .unwrap();
    let (n, csv) = run(
        &db,
        Dataset::LimitWindows,
        DataFormat::Csv,
        &Filters::default(),
        false,
    );
    assert_eq!(n, 2);
    let mut lines = csv.lines();
    assert_eq!(
        lines.next().unwrap(),
        "time,tool,window,used_percent,window_minutes,resets_at,origin,plan"
    );
    assert!(lines
        .next()
        .unwrap()
        .starts_with("2025-03-02T01:00:00.000Z,claude_code,5h,40.0,300,2025-03-02T02:00:00.000Z"));
    let only_codex = Filters {
        sources: vec!["codex".into()],
        ..Default::default()
    };
    assert_eq!(
        run(
            &db,
            Dataset::LimitWindows,
            DataFormat::Csv,
            &only_codex,
            false
        )
        .0,
        1
    );
    let later = Filters {
        from_day: Some(day(2025, 3, 3)),
        ..Default::default()
    };
    assert_eq!(
        run(&db, Dataset::LimitWindows, DataFormat::Csv, &later, false).0,
        0
    );
    let (n, csv) = run(
        &db,
        Dataset::Resets,
        DataFormat::Csv,
        &Filters::default(),
        false,
    );
    assert_eq!(n, 1);
    assert!(csv
        .lines()
        .nth(1)
        .unwrap()
        .contains(",unscheduled,40.0,1.0,,2.5,"));
}
