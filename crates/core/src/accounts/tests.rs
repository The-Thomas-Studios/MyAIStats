use base64::Engine;
use serde_json::json;

use super::*;
use crate::db::Db;
use crate::model::{LimitSnapshot, UsageEvent};
use crate::query::{event_where, prepare_tag_rollup, Filters, Where};
use crate::testutil;

const T0: i64 = 1_797_000_000_000; // 2026-12-11T14:40:00Z
const DAY: i64 = 86_400_000;
const HOME: &str = "/home/demo/.claude";
const WORK: &str = "/home/demo/.claude-work";

fn jwt(claims: Value) -> String {
    let e = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    format!(
        "{}.{}.sig",
        e.encode(b"{\"alg\":\"none\"}"),
        e.encode(claims.to_string())
    )
}

#[test]
fn login_files_name_the_account() {
    let c = claude_identity(
        &json!({ "numStartups": 3, "oauthAccount": { "accountUuid": "uuid-1", "emailAddress": "me@example.com",
                 "organizationName": "Example Corp" }, "projects": {} })
        .to_string(),
    )
    .unwrap();
    assert_eq!(c.email.as_deref(), Some("me@example.com"));
    assert_eq!(c.org.as_deref(), Some("Example Corp"));
    // The raw id is not kept: the key is a hash of it.
    assert_eq!(c.key.len(), 16);
    assert!(!c.key.contains("uuid"));
    assert_eq!(claude_identity(r#"{"numStartups": 3}"#), None);
    assert_eq!(claude_identity("not json"), None);

    let token = jwt(json!({ "email": "dev@example.com",
        "https://api.openai.com/auth": { "chatgpt_plan_type": "plus", "chatgpt_account_id": "acct-1" } }));
    let x = codex_identity(
        &json!({ "OPENAI_API_KEY": null, "tokens": { "id_token": token, "access_token": "placeholder-token",
                 "account_id": "acct-1" } })
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        (x.email.as_deref(), x.plan.as_deref()),
        (Some("dev@example.com"), Some("plus"))
    );
    let key = codex_identity(r#"{"OPENAI_API_KEY": "placeholder-key"}"#).unwrap();
    assert_eq!((key.email, key.plan.as_deref()), (None, Some("api")));
    assert_eq!(codex_identity(r#"{"OPENAI_API_KEY": null}"#), None);

    let g = gemini_identity(r#"{"active": "me@example.com", "old": ["old@example.com"]}"#).unwrap();
    assert_eq!(g.email.as_deref(), Some("me@example.com"));
    // The same email in two tools is two accounts.
    assert_ne!(
        g.key,
        claude_identity(r#"{"oauthAccount":{"emailAddress":"me@example.com"}}"#)
            .unwrap()
            .key
    );
}

#[test]
fn logins_are_found_in_every_config_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    std::fs::create_dir_all(home.join(".claude/projects")).unwrap();
    std::fs::write(
        home.join(".claude.json"),
        json!({ "oauthAccount": { "accountUuid": "u1", "emailAddress": "me@example.com" } })
            .to_string(),
    )
    .unwrap();
    std::fs::create_dir_all(home.join(".codex")).unwrap();
    std::fs::write(
        home.join(".codex/auth.json"),
        r#"{"OPENAI_API_KEY":"placeholder-key"}"#,
    )
    .unwrap();
    std::fs::create_dir_all(home.join(".gemini")).unwrap();
    std::fs::write(
        home.join(".gemini/google_accounts.json"),
        r#"{"active":"me@example.com"}"#,
    )
    .unwrap();
    let env = Env::with_home(home, crate::env::Os::Linux);
    let found = detect(&env);
    let got: Vec<(&str, bool, Option<&str>)> = found
        .iter()
        .map(|l| (l.source, l.main, l.identity.email.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            ("claude_code", true, Some("me@example.com")),
            ("codex", true, None),
            ("gemini", true, Some("me@example.com"))
        ]
    );
    assert_eq!(found[0].root, home.join(".claude").to_string_lossy());

    // A second folder from CLAUDE_CONFIG_DIR has its own login file.
    let work = home.join("work-claude");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        work.join(".claude.json"),
        json!({ "oauthAccount": { "accountUuid": "u2", "emailAddress": "me@example.org" } })
            .to_string(),
    )
    .unwrap();
    let mut env = Env::with_home(home, crate::env::Os::Linux);
    env.vars.insert(
        "CLAUDE_CONFIG_DIR".into(),
        format!("{},{}", home.join(".claude").display(), work.display()),
    );
    let claude: Vec<(bool, Option<String>)> = detect(&env)
        .into_iter()
        .filter(|l| l.source == "claude_code")
        .map(|l| (l.main, l.identity.email))
        .collect();
    assert_eq!(
        claude,
        [
            (true, Some("me@example.com".into())),
            (false, Some("me@example.org".into()))
        ]
    );
}

fn ev(key: &str, session: &str, ts: i64, cost: f64) -> UsageEvent {
    let mut e = UsageEvent::new("claude_code", key, "claude-sonnet-4-5", ts);
    e.session_id = Some(session.into());
    e.project_path = Some("/home/demo/work/atlas".into());
    e.tokens.output = 100;
    e.cost_reported = Some(cost);
    e
}

fn login(root: &str, email: &str, changed_at: i64, main: bool) -> Login {
    Login {
        source: "claude_code",
        root: root.into(),
        identity: Identity {
            key: key_of("claude_code", email),
            email: Some(email.into()),
            org: None,
            plan: None,
        },
        changed_at,
        main,
    }
}

fn snap(observed_at: i64, used: f64) -> LimitSnapshot {
    LimitSnapshot {
        tool: "claude_code".into(),
        window: "5h".into(),
        used_percent: Some(used),
        window_minutes: Some(300),
        resets_at: None,
        observed_at,
        is_estimate: false,
        origin: "claude_oauth".into(),
        plan: None,
    }
}

/// s1 and s3 in the home folder (s3 after its login changed), s2 in the work folder, s4 from
/// another machine.
fn fixture() -> Db {
    let mut db = testutil::db_with(
        &[
            ev("a1", "s1", T0, 3.0),
            ev("a2", "s1", T0 + 60_000, 1.0),
            ev("b1", "s2", T0, 2.0),
            ev("c1", "s3", T0 + 2 * DAY, 5.0),
            ev("d1", "s4", T0, 7.0),
        ],
        "UTC",
    );
    let tx = db.transaction().unwrap();
    for (id, path) in [
        (1, format!("{HOME}/projects/atlas/s1.jsonl")),
        (2, format!("{WORK}/projects/atlas/s2.jsonl")),
        (3, format!("{HOME}/projects/atlas/s3.jsonl")),
    ] {
        tx.execute(
            "INSERT INTO source_file(id, path, source) VALUES(?1, ?2, 'claude_code')",
            params![id, path],
        )
        .unwrap();
    }
    tx.execute_batch(
        "UPDATE usage_event SET file_id = 1 WHERE session_id = 's1';
         UPDATE usage_event SET file_id = 2 WHERE session_id = 's2';
         UPDATE usage_event SET file_id = 3 WHERE session_id = 's3';
         UPDATE session SET machine = 'laptop' WHERE session_id = 's4';",
    )
    .unwrap();
    Db::insert_limits(&tx, &[snap(T0, 40.0), snap(T0 + 2 * DAY, 10.0)]).unwrap();
    // First scan: the home folder is signed in as `me`, the work folder as `work`.
    assert!(sync(
        &tx,
        &[
            login(HOME, "me@example.com", T0 - DAY, true),
            login(WORK, "work@example.org", T0 - DAY, false)
        ],
        T0 + DAY,
    )
    .unwrap());
    // Later the home folder signs in as `alt`; nothing changes on the next scan with the same logins.
    assert!(sync(
        &tx,
        &[login(HOME, "alt@example.com", T0 + DAY + DAY / 2, true)],
        T0 + 3 * DAY
    )
    .unwrap());
    assert!(!sync(
        &tx,
        &[login(HOME, "alt@example.com", T0 + DAY + DAY / 2, true)],
        T0 + 3 * DAY
    )
    .unwrap());
    tx.commit().unwrap();
    db
}

fn id_of(conn: &Connection, email: &str) -> i64 {
    conn.query_row("SELECT id FROM account WHERE email = ?1", [email], |r| {
        r.get(0)
    })
    .unwrap()
}

#[test]
fn sessions_and_limits_get_the_login_of_their_folder_at_the_time() {
    let db = fixture();
    let c = &db.conn;
    let (me, work, alt) = (
        id_of(c, "me@example.com"),
        id_of(c, "work@example.org"),
        id_of(c, "alt@example.com"),
    );
    assert_eq!(of_session(c, "claude_code", "s1").unwrap(), Some(me));
    assert_eq!(of_session(c, "claude_code", "s2").unwrap(), Some(work));
    assert_eq!(of_session(c, "claude_code", "s3").unwrap(), Some(alt));
    // Another machine's sessions have no account.
    assert_eq!(of_session(c, "claude_code", "s4").unwrap(), None);
    // Limits follow the main folder: `me` before the switch, `alt` after.
    let mut st = c
        .prepare("SELECT account_id FROM limit_snapshot ORDER BY observed_at")
        .unwrap();
    let limits: Vec<i64> = st
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(limits, [me, alt]);

    let list = list(c, CostMode::Reported).unwrap();
    let got: Vec<(&str, bool, i64, f64)> = list
        .iter()
        .map(|a| (a.label.as_deref().unwrap(), a.current, a.sessions, a.cost))
        .collect();
    assert_eq!(
        got,
        [
            ("me@example.com", false, 1, 4.0),
            ("work@example.org", false, 1, 2.0),
            ("alt@example.com", true, 1, 5.0)
        ]
    );
    assert_eq!(list[0].folders, [HOME]);
}

#[test]
fn the_account_filter_works_on_sessions_events_and_rollups() {
    let db = fixture();
    let c = &db.conn;
    let me = id_of(c, "me@example.com");
    let alt = id_of(c, "alt@example.com");
    let f = Filters {
        accounts: vec![me, alt],
        ..Filters::default()
    };
    let w = Where::new(&f, true, true);
    let n: i64 = c
        .query_row(
            &format!("SELECT count(*) FROM session {}", w.sql),
            rusqlite::params_from_iter(w.params.iter()),
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 2);
    let w = event_where(&f);
    let cost: f64 = c
        .query_row(
            &format!("SELECT sum(cost_reported) FROM usage_event {}", w.sql),
            rusqlite::params_from_iter(w.params.iter()),
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cost, 9.0);
    // The dashboards read a prepared rollup; uncached they read the events.
    let mut f2 = f.clone();
    f2.tag_table = Some(prepare_tag_rollup(c, &f).unwrap());
    for f in [&f, &f2] {
        let w = Where::new(f, false, true);
        let cost: f64 = c
            .query_row(
                &format!("SELECT sum(cost_reported) FROM {} {}", w.from, w.sql),
                rusqlite::params_from_iter(w.params.iter()),
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cost, 9.0);
    }
    // Accounts and tags together keep sessions with both.
    c.execute_batch(
        "INSERT INTO tag(id, name, color, builtin) VALUES(100, 'x', '', 0);
         INSERT INTO session_tag(source, session_id, tag_id) VALUES('claude_code', 's2', 100), ('claude_code', 's3', 100);",
    )
    .unwrap();
    let both = Filters {
        accounts: vec![me, alt],
        tags: vec![100],
        ..Filters::default()
    };
    let w = Where::new(&both, true, true);
    let ids: String = c
        .query_row(
            &format!("SELECT group_concat(session_id) FROM session {}", w.sql),
            rusqlite::params_from_iter(w.params.iter()),
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ids, "s3");
}

#[test]
fn accounts_can_be_renamed() {
    let mut db = fixture();
    let me = id_of(&db.conn, "me@example.com");
    let tx = db.transaction().unwrap();
    rename(&tx, me, Some("  Personal ")).unwrap();
    assert!(rename(&tx, 999, Some("x")).is_err());
    assert!(rename(&tx, me, Some(&"x".repeat(61))).is_err());
    tx.commit().unwrap();
    let a = &list(&db.conn, CostMode::Api).unwrap()[0];
    assert_eq!(
        (a.label.as_deref(), a.name.as_deref()),
        (Some("Personal"), Some("Personal"))
    );
    let tx = db.transaction().unwrap();
    rename(&tx, me, Some("")).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        list(&db.conn, CostMode::Api).unwrap()[0].label.as_deref(),
        Some("me@example.com")
    );
}
