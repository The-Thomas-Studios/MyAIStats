use std::collections::HashMap;

use serde_json::json;

use super::*;
use crate::model::UsageEvent;
use crate::testutil::db_with;

const DAY: i64 = 86_400_000;
const T0: i64 = 1_765_000_000_000;

fn ev(n: i64, session: &str, path: &str, ts: i64) -> UsageEvent {
    let mut e = UsageEvent::new("claude_code", format!("k{n}"), "claude-sonnet-4-5", ts);
    e.session_id = Some(session.into());
    e.project_path = Some(path.into());
    e.tokens.input = 100;
    e
}

fn mask() -> Mask {
    let db = db_with(
        &[
            ev(1, "session-one-0001", "/home/demo/work/zeta", T0),
            ev(2, "session-two-0002", "/home/demo/work/alpha", T0 + DAY),
            ev(
                3,
                "session-three-03",
                "/home/demo/work/zeta/sub",
                T0 + 2 * DAY,
            ),
        ],
        "UTC",
    );
    db.conn
        .execute(
            "INSERT INTO git_repo(root, scanned_at) VALUES('/home/demo/work/zeta', 0), ('/home/demo/other-repo', 0)",
            [],
        )
        .unwrap();
    Mask::build(&db.conn, Some("/home/demo")).unwrap()
}

#[test]
fn aliases_follow_first_use_not_size_or_name() {
    let m = mask();
    // zeta was used first, so it is Project A even though alpha sorts first by name.
    assert_eq!(m.project("zeta"), Some("Project A"));
    assert_eq!(m.project("alpha"), Some("Project B"));
    assert_eq!(m.project("sub"), Some("Project C"));
    // An unrelated repository gets the next letter; its folder name too.
    assert_eq!(
        m.string("/home/demo/other-repo").as_deref(),
        Some("Project D")
    );
    assert_eq!(m.project("other-repo"), Some("Project D"));
    assert_eq!(project_letter(26), "Project AA");
}

#[test]
fn strings_paths_and_home() {
    let m = mask();
    assert_eq!(
        m.string("/home/demo/work/zeta").as_deref(),
        Some("Project A")
    );
    // The longest known path wins; anything below a known path gets its alias.
    assert_eq!(
        m.string("/home/demo/work/zeta/sub").as_deref(),
        Some("Project C")
    );
    assert_eq!(
        m.string("/home/demo/work/zeta/src/main.rs").as_deref(),
        Some("Project A")
    );
    // Not a prefix match on a partial folder name.
    assert_eq!(
        m.string("/home/demo/work/zetatwo").as_deref(),
        Some("~/work/zetatwo")
    );
    assert_eq!(m.string("claude-sonnet-4-5"), None);
    assert_eq!(m.string(""), None);
}

#[test]
fn json_is_masked_by_value_and_key() {
    let m = mask();
    let mut v = json!({
        "project": "zeta",
        "paths": ["/home/demo/work/alpha"],
        "source": "zeta",
        "model": "alpha",
        "sessionId": "session-one-0001",
        "subject": "Fix the billing bug",
        "note": "private note",
        "rows": [{ "label": "alpha", "branch": "feature/secret" }],
        "cost": 1.5,
    });
    let mut short = HashMap::new();
    m.apply(&mut v, &mut short);
    assert_eq!(v["project"], "Project A");
    assert_eq!(v["paths"][0], "Project B");
    // Tool and model ids are never masked.
    assert_eq!(
        (v["source"].as_str(), v["model"].as_str()),
        (Some("zeta"), Some("alpha"))
    );
    assert_eq!(v["sessionId"], "session-…");
    assert_eq!(short["session-…"], "session-one-0001");
    assert!(v["subject"].is_null() && v["note"].is_null() && v["rows"][0]["branch"].is_null());
    assert_eq!(v["rows"][0]["label"], "Project B");
    assert_eq!(v["cost"], 1.5);
}

#[test]
fn colliding_session_prefixes_get_longer() {
    let mut short = HashMap::new();
    let a = shorten_session("session-one-0001", &mut short);
    let b = shorten_session("session-two-0002", &mut short);
    assert_ne!(a, b);
    assert_eq!(short[&a], "session-one-0001");
    assert_eq!(short[&b], "session-two-0002");
    // Stable for the same id; short ids stay as they are.
    assert_eq!(shorten_session("session-one-0001", &mut short), a);
    assert_eq!(shorten_session("abc", &mut short), "abc");
}

#[test]
fn free_text_replaces_whole_words_only() {
    let m = mask();
    assert_eq!(
        m.text("Spike in zeta (/home/demo/work/alpha/x): zetas, zeta-2 and alpha."),
        "Spike in Project A (Project B/x): zetas, zeta-2 and Project B."
    );
}

#[test]
fn filters_map_back_to_real_values() {
    let m = mask();
    let mut f = Filters {
        projects: vec!["Project B".into(), "unknown".into()],
        ..Filters::default()
    };
    m.unmask_filters(&mut f);
    assert_eq!(f.projects, vec!["alpha".to_string(), "unknown".to_string()]);
}
