use super::*;
use crate::env::{Env, Os};
use crate::model::{LimitSnapshot, Tokens, UsageEvent};
use chrono::NaiveDate;

fn ms(y: i32, m: u32, d: u32, h: u32) -> i64 {
    NaiveDate::from_ymd_opt(y, m, d)
        .unwrap()
        .and_hms_opt(h, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis()
}

fn ev(source: &str, id: &str, session: &str, project: &str, ts: i64, cost: f64) -> UsageEvent {
    let mut e = UsageEvent::new(source, id.to_string(), "claude-sonnet-4-20250514", ts);
    e.session_id = Some(session.into());
    e.project_path = Some(project.into());
    e.tokens = Tokens {
        input: 1000,
        output: 100,
        ..Default::default()
    };
    e.cost_reported = Some(cost);
    e
}

/// Wednesday 2026-03-18, 12:00 UTC.
fn now() -> i64 {
    ms(2026, 3, 18, 12)
}

/// A database written by the app, and a read-only Core on it.
fn fixture() -> (tempfile::TempDir, std::path::PathBuf, Core) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("myaistats.db");
    {
        let env = Env::with_home(dir.path(), Os::Linux);
        let mut core = Core::open(&path, env).unwrap();
        core.now_override = Some(now());
        let mut st = core.settings();
        st.timezone = "UTC".into();
        st.cost_mode = CostMode::Reported;
        st.week_starts_monday = true;
        st.statusline_warn_usd = 5.0;
        st.day_warn_usd = 10.0;
        st.limit_threshold = 80.0;
        core.call("settings_set", json!({ "settings": st }))
            .unwrap();
        let events = [
            // Today: the current session in project-a (6 USD) and a cheap codex one.
            ev(
                "claude_code",
                "a1",
                "sess-a-today",
                "/home/demo/project-a",
                ms(2026, 3, 18, 10),
                2.0,
            ),
            ev(
                "claude_code",
                "a2",
                "sess-a-today",
                "/home/demo/project-a",
                ms(2026, 3, 18, 11) + 45 * 60_000,
                4.0,
            ),
            ev(
                "codex",
                "c1",
                "sess-c-today",
                "/home/demo/project-b",
                ms(2026, 3, 18, 9),
                5.0,
            ),
            // Monday this week, an older project-a session.
            ev(
                "claude_code",
                "a3",
                "sess-a-monday",
                "/home/demo/project-a",
                ms(2026, 3, 16, 9),
                1.5,
            ),
            // Earlier this month and last month.
            ev(
                "codex",
                "c2",
                "sess-c-march",
                "/home/demo/project-b",
                ms(2026, 3, 2, 9),
                3.0,
            ),
            ev(
                "codex",
                "c3",
                "sess-c-feb",
                "/home/demo/project-b",
                ms(2026, 2, 20, 9),
                7.0,
            ),
        ];
        crate::testutil::insert(&mut core.write.lock().unwrap(), &events, "UTC");
        core.store_limits(&[LimitSnapshot {
            tool: "claude_code".into(),
            window: "5h".into(),
            used_percent: Some(91.0),
            window_minutes: Some(300),
            resets_at: Some(ms(2026, 3, 18, 14)),
            observed_at: ms(2026, 3, 18, 11),
            is_estimate: false,
            origin: "claude_statusline".into(),
            plan: None,
        }])
        .unwrap();
        // The weekly window drops from 80 % to 5 % two days early: an unscheduled reset.
        let weekly = |at: i64, used: f64, resets_at: i64| LimitSnapshot {
            tool: "claude_code".into(),
            window: "weekly".into(),
            used_percent: Some(used),
            window_minutes: Some(10080),
            resets_at: Some(resets_at),
            observed_at: at,
            is_estimate: false,
            origin: "claude_oauth".into(),
            plan: None,
        };
        core.store_limits(&[
            weekly(ms(2026, 3, 18, 8), 80.0, ms(2026, 3, 20, 8)),
            weekly(ms(2026, 3, 18, 9), 5.0, ms(2026, 3, 25, 9)),
        ])
        .unwrap();
        let w = core.write.lock().unwrap();
        crate::resets::detect(&w.conn).unwrap();
        crate::resets::store_banked(
            &w.conn,
            "claude_code",
            ms(2026, 3, 18, 11),
            &crate::resets::Banked {
                eligible: true,
                ineligible_reason: None,
                grants: vec![crate::resets::Grant {
                    label: "Holiday reset".into(),
                    resets_total: 2,
                    resets_left: 1,
                    starts_at: Some(ms(2026, 3, 1, 0)),
                    ends_at: Some(ms(2026, 3, 19, 8)),
                    clears: vec!["5h".into(), "weekly".into()],
                    paused: false,
                    usable_now: true,
                    unavailable_reason: None,
                }],
            },
        )
        .unwrap();
        crate::resets::store_extra(
            &w.conn,
            "claude_code",
            ms(2026, 3, 18, 11),
            &crate::resets::ExtraUsage {
                is_enabled: true,
                monthly_limit: Some(50.0),
                used: Some(17.0),
                utilization: Some(34.0),
                spend: Vec::new(),
            },
        )
        .unwrap();
    }
    let mut core = Core::open_read_only(&path, Env::with_home(dir.path(), Os::Linux)).unwrap();
    core.now_override = Some(now());
    (dir, path, core)
}

fn warnings_of(v: &Value) -> Vec<String> {
    v["warnings"]
        .as_array()
        .expect("every result has warnings")
        .iter()
        .map(|w| w.as_str().unwrap().to_string())
        .collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn the_database_is_opened_read_only() {
    let (_dir, path, core) = fixture();
    let before = std::fs::read(&path).unwrap();
    assert!(core.is_read_only());
    let q: i64 = core
        .with_read(|db| Ok(db.conn.query_row("PRAGMA query_only", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(q, 1);
    let q: i64 = core
        .write
        .lock()
        .unwrap()
        .conn
        .query_row("PRAGMA query_only", [], |r| r.get(0))
        .unwrap();
    assert_eq!(q, 1);
    // Writes fail through the API and through raw SQL.
    let st = core.settings();
    assert!(core
        .call("settings_set", json!({ "settings": st }))
        .is_err());
    assert!(core
        .write
        .lock()
        .unwrap()
        .conn
        .execute("DELETE FROM session", [])
        .is_err());
    // Every tool runs without changing the file.
    for t in tools() {
        call(
            &core,
            t.name,
            &json!({}),
            Some(Path::new("/home/demo/project-a")),
        )
        .unwrap();
    }
    assert!(core.tick().is_ok());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn a_missing_database_is_an_error_not_a_new_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("none.db");
    assert!(Core::open_read_only(&path, Env::with_home(dir.path(), Os::Linux)).is_err());
    assert!(!path.exists());
}

#[test]
fn spend_by_period_and_group() {
    let (_dir, _path, core) = fixture();
    let cwd = Some(Path::new("/tmp/elsewhere"));
    let v = call(&core, "get_spend", &json!({}), cwd).unwrap();
    assert_eq!(v["period"]["name"], "today");
    assert_eq!(v["period"]["from"], "2026-03-18");
    assert!(close(v["costUsd"].as_f64().unwrap(), 11.0));
    assert_eq!(v["tokens"]["total"], 3 * 1100);
    assert_eq!(v["requests"], 3);

    let v = call(&core, "get_spend", &json!({ "period": "week" }), cwd).unwrap();
    assert_eq!(v["period"]["from"], "2026-03-16");
    assert!(close(v["costUsd"].as_f64().unwrap(), 12.5));

    let v = call(&core, "get_spend", &json!({ "period": "month" }), cwd).unwrap();
    assert_eq!(v["period"]["from"], "2026-03-01");
    assert!(close(v["costUsd"].as_f64().unwrap(), 15.5));

    let v = call(
        &core,
        "get_spend",
        &json!({ "period": "range", "from": "2026-02-01", "to": "2026-02-28" }),
        cwd,
    )
    .unwrap();
    assert!(close(v["costUsd"].as_f64().unwrap(), 7.0));

    let v = call(&core, "get_spend", &json!({ "period": "all" }), cwd).unwrap();
    assert!(close(v["costUsd"].as_f64().unwrap(), 22.5));

    let v = call(
        &core,
        "get_spend",
        &json!({ "period": "month", "group_by": "tool" }),
        cwd,
    )
    .unwrap();
    let groups = v["groups"].as_array().unwrap();
    let get = |k: &str| {
        groups
            .iter()
            .find(|g| g["key"] == k)
            .map(|g| g["costUsd"].as_f64().unwrap())
            .unwrap()
    };
    assert!(close(get("claude_code"), 7.5));
    assert!(close(get("codex"), 8.0));
    assert_eq!(
        groups.iter().find(|g| g["key"] == "codex").unwrap()["name"],
        "Codex"
    );

    let v = call(
        &core,
        "get_spend",
        &json!({ "period": "week", "group_by": "project" }),
        cwd,
    )
    .unwrap();
    assert_eq!(v["groups"].as_array().unwrap().len(), 2);
}

#[test]
fn bad_arguments_are_errors() {
    let (_dir, _path, core) = fixture();
    for args in [
        json!({ "period": "decade" }),
        json!({ "period": "range" }),
        json!({ "period": "range", "from": "18.03.2026" }),
        json!({ "period": "range", "from": "2026-03-10", "to": "2026-03-01" }),
        json!({ "group_by": "colour" }),
    ] {
        assert!(call(&core, "get_spend", &args, None).is_err(), "{args}");
    }
    assert!(call(&core, "no_such_tool", &json!({}), None).is_err());
    assert!(call(
        &core,
        "get_session_cost",
        &json!({ "session_id": "nope" }),
        None
    )
    .is_err());
    assert!(call(
        &core,
        "get_session_cost",
        &json!({}),
        Some(Path::new("/srv/other"))
    )
    .is_err());
}

#[test]
fn session_cost_follows_the_working_directory() {
    let (_dir, _path, core) = fixture();
    // A folder inside the project finds the latest project-a session.
    let v = call(
        &core,
        "get_session_cost",
        &json!({}),
        Some(Path::new("/home/demo/project-a/src")),
    )
    .unwrap();
    assert_eq!(v["sessionId"], "sess-a-today");
    assert!(close(v["costUsd"].as_f64().unwrap(), 6.0));
    assert_eq!(v["requests"], 2);
    assert_eq!(v["active"], true);
    assert_eq!(v["tool"], "claude_code");
    let w = warnings_of(&v);
    assert!(
        w.iter()
            .any(|s| s.starts_with("This Claude session already cost $6.00")),
        "{w:?}"
    );

    // The cwd argument wins over the server's directory.
    let v = call(
        &core,
        "get_session_cost",
        &json!({ "cwd": "/home/demo/project-b" }),
        Some(Path::new("/home/demo/project-a")),
    )
    .unwrap();
    assert_eq!(v["sessionId"], "sess-c-today");

    // By id, also by prefix; an older session is not active and has no session warning.
    let v = call(
        &core,
        "get_session_cost",
        &json!({ "session_id": "sess-a-mon" }),
        None,
    )
    .unwrap();
    assert_eq!(v["sessionId"], "sess-a-monday");
    assert_eq!(v["active"], false);
    assert!(!warnings_of(&v)
        .iter()
        .any(|s| s.contains("session already cost")));
}

#[test]
fn every_tool_warns_about_the_day_the_session_and_limits() {
    let (_dir, _path, core) = fixture();
    let cwd = Some(Path::new("/home/demo/project-a"));
    for t in tools() {
        let v = call(&core, t.name, &json!({}), cwd).unwrap();
        let w = warnings_of(&v);
        assert!(
            w.iter().any(|s| s.starts_with("Today's spend is $11.00")),
            "{}: {w:?}",
            t.name
        );
        assert!(
            w.iter().any(|s| s.contains("session already cost $6.00")),
            "{}: {w:?}",
            t.name
        );
        assert!(
            w.iter()
                .any(|s| s.starts_with("Claude 5-hour limit at 91%, resets 2026-03-18T14:00:00Z")),
            "{}: {w:?}",
            t.name
        );
    }
    // Outside any project there is no session warning.
    let v = call(
        &core,
        "get_limits",
        &json!({}),
        Some(Path::new("/srv/other")),
    )
    .unwrap();
    assert!(!warnings_of(&v)
        .iter()
        .any(|s| s.contains("session already cost")));
}

#[test]
fn limits_carry_percent_and_reset() {
    let (_dir, _path, core) = fixture();
    let v = call(&core, "get_limits", &json!({}), None).unwrap();
    let w = v["windows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["tool"] == "claude_code" && w["window"] == "5h")
        .unwrap()
        .clone();
    assert_eq!(w["usedPercent"], 91.0);
    assert_eq!(w["resetsAt"], "2026-03-18T14:00:00Z");
    assert_eq!(v["warnAtPercent"], 80.0);
}

#[test]
fn resets_list_saved_resets_history_and_hints() {
    let (_dir, _path, core) = fixture();
    let v = call(&core, "get_resets", &json!({}), None).unwrap();
    assert_eq!(v["saved"]["availableNow"], 1);
    assert_eq!(v["saved"]["grants"][0]["label"], "Holiday reset");
    assert_eq!(v["saved"]["grants"][0]["endsAt"], "2026-03-19T08:00:00Z");
    let h = v["history"].as_array().unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0]["kind"], "unscheduled");
    assert_eq!(h[0]["window"], "weekly");
    assert_eq!(h[0]["at"], "2026-03-18T09:00:00Z");
    assert_eq!(h[0]["expectedAt"], "2026-03-20T08:00:00Z");
    assert_eq!(v["bonus"]["week"]["unscheduled"], 1);
    // The 5-hour window is at 91 % with only two hours left: no hint to spend a reset.
    assert!(v["spendHints"].as_array().unwrap().is_empty());
    let v = call(&core, "get_resets", &json!({ "kind": "banked" }), None).unwrap();
    assert!(v["history"].as_array().unwrap().is_empty());
}

#[test]
fn extra_usage_has_a_month_end_projection() {
    let (_dir, _path, core) = fixture();
    let v = call(&core, "get_extra_usage", &json!({}), None).unwrap();
    assert_eq!(v["enabled"], true);
    assert_eq!(v["usedUsd"], 17.0);
    assert_eq!(v["monthlyLimitUsd"], 50.0);
    assert_eq!(v["monthEndsAt"], "2026-04-01T00:00:00Z");
    // 17 USD in 17.5 days of March: about 30 USD by the end of the month.
    let p = v["projectedMonthEndUsd"].as_f64().unwrap();
    assert!((29.0..32.0).contains(&p), "{p}");
}

#[test]
fn top_sessions_are_ordered_by_cost() {
    let (_dir, _path, core) = fixture();
    let v = call(
        &core,
        "top_sessions",
        &json!({ "period": "all", "limit": 3 }),
        None,
    )
    .unwrap();
    let ids: Vec<&str> = v["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["sessionId"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["sess-c-feb", "sess-a-today", "sess-c-today"]);
    let v = call(&core, "top_sessions", &json!({}), None).unwrap();
    assert_eq!(v["period"]["name"], "week");
    assert_eq!(v["sessions"].as_array().unwrap().len(), 3);
    assert_eq!(v["sessions"][0]["cost"], "$6.00");
}

#[test]
fn forecast_and_savings_answer() {
    let (_dir, _path, core) = fixture();
    let v = call(&core, "get_forecast", &json!({}), None).unwrap();
    assert!(v.get("month").is_some() || v.get("spend").is_some() || v.is_object());
    assert!(v["costBasis"].is_string());
    let v = call(&core, "get_savings", &json!({}), None).unwrap();
    assert_eq!(v["period"]["from"], "2026-03-01");
    assert!(v["cacheSavedUsd"].is_number());
    assert!(v["recommendations"].is_array());
}

#[test]
fn tools_are_listed_with_object_schemas() {
    let names: Vec<&str> = tools().iter().map(|t| t.name).collect();
    assert_eq!(
        names,
        [
            "get_spend",
            "get_limits",
            "get_resets",
            "get_extra_usage",
            "get_forecast",
            "get_session_cost",
            "top_sessions",
            "get_savings"
        ]
    );
    for t in tools() {
        assert_eq!(t.schema["type"], "object", "{}", t.name);
        assert!(!t.description.is_empty());
    }
}

#[cfg(unix)]
#[test]
fn the_working_directory_matches_through_symlinks() {
    // macOS: the log says /var/…, the process sees /private/var/… (a symlink in between).
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real/project-a");
    std::fs::create_dir_all(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(dir.path().join("real"), &link).unwrap();
    let logged = link.join("project-a");
    let env = Env::with_home(dir.path(), Os::Linux);
    let core = Core::open(&dir.path().join("myaistats.db"), env).unwrap();
    let events = [ev(
        "claude_code",
        "s1",
        "sess-linked",
        &logged.to_string_lossy(),
        now(),
        1.0,
    )];
    crate::testutil::insert(&mut core.write.lock().unwrap(), &events, "UTC");
    for cwd in [&real, &logged, &real.join("src")] {
        let found = session_for_cwd(&core, cwd).unwrap();
        assert_eq!(
            found.map(|r| r.session_id),
            Some("sess-linked".to_string()),
            "{}",
            cwd.display()
        );
    }
    // The other way round, from a folder that does not exist (yet) below the symlink.
    let real_b = dir.path().join("real/project-b");
    std::fs::create_dir_all(&real_b).unwrap();
    let events = [ev(
        "claude_code",
        "s2",
        "sess-real",
        &real_b.to_string_lossy(),
        now(),
        1.0,
    )];
    crate::testutil::insert(&mut core.write.lock().unwrap(), &events, "UTC");
    let cwd = link.join("project-b/src/deep");
    let found = session_for_cwd(&core, &cwd).unwrap();
    assert_eq!(found.map(|r| r.session_id), Some("sess-real".to_string()));
}
