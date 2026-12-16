use super::*;
use crate::agents::store;
use crate::model::{Activity, ToolCall, UsageEvent};
use crate::testutil;

const T0: i64 = 1_797_000_000_000; // 2026-12-11T14:40:00Z
const ROOT: &str = "/home/demo/work/atlas";

#[test]
fn branches_name_the_work_type_by_their_prefix() {
    assert_eq!(kind_from_branch("fix/pagination"), Some("bug"));
    assert_eq!(kind_from_branch("hotfix-login"), Some("bug"));
    assert_eq!(kind_from_branch("feature/csv-export"), Some("feature"));
    assert_eq!(kind_from_branch("feat_dark_mode"), Some("feature"));
    assert_eq!(kind_from_branch("refactor/auth"), Some("refactor"));
    assert_eq!(kind_from_branch("perf/search-index"), Some("refactor"));
    assert_eq!(kind_from_branch("docs/openapi"), Some("docs"));
    assert_eq!(kind_from_branch("test/retry"), Some("tests"));
    assert_eq!(kind_from_branch("chore/settings-v2"), Some("other"));
    // The main line and names without a prefix say nothing.
    assert_eq!(kind_from_branch("main"), None);
    assert_eq!(kind_from_branch("fix"), None);
    assert_eq!(kind_from_branch("claude/hopeful-knuth"), None);
    assert_eq!(kind_from_branch("refs/heads/fix/x"), Some("bug"));
}

#[test]
fn commit_subjects_name_the_work_type() {
    assert_eq!(
        kind_from_subject("fix(api)!: drop the v1 route"),
        Some("bug")
    );
    assert_eq!(kind_from_subject("feat: add CSV export"), Some("feature"));
    assert_eq!(kind_from_subject("docs: explain limits"), Some("docs"));
    assert_eq!(kind_from_subject("test(core): cover resets"), Some("tests"));
    assert_eq!(kind_from_subject("chore: bump deps"), Some("other"));
    assert_eq!(kind_from_subject("Fix pagination off-by-one"), Some("bug"));
    assert_eq!(
        kind_from_subject("Add dark mode toggle (#12)"),
        Some("feature")
    );
    assert_eq!(
        kind_from_subject("Refactor auth middleware"),
        Some("refactor")
    );
    assert_eq!(kind_from_subject("Update README"), Some("docs"));
    assert_eq!(
        kind_from_subject("Update tests for the parser"),
        Some("tests")
    );
    assert_eq!(kind_from_subject("Update changelog"), Some("docs"));
    assert_eq!(kind_from_subject("Improve error messages"), None);
    // A colon in a sentence is not a commit type.
    assert_eq!(kind_from_subject("Note: this works"), None);
}

#[test]
fn edited_files_say_docs_or_tests_only_when_they_dominate() {
    assert_eq!(file_class("docs/limits.md"), "docs");
    assert_eq!(file_class("README.md"), "docs");
    assert_eq!(file_class("src/a.test.ts"), "tests");
    assert_eq!(file_class("crates/core/src/timing/tests.rs"), "code");
    assert_eq!(file_class("crates/core/tests/scan.rs"), "tests");
    assert_eq!(file_class("pkg/api_test.go"), "tests");
    assert_eq!(file_class("tests/test_api.py"), "tests");
    assert_eq!(file_class("C:\\work\\app\\Docs\\Guide.rst"), "docs");
    assert_eq!(file_class("src/main.rs"), "code");
    assert_eq!(
        kind_from_files(["docs/a.md", "docs/b.md", "README.md", "src/x.rs"]),
        Some("docs")
    );
    assert_eq!(kind_from_files(["e2e/a.spec.ts", "src/x.ts"]), None);
    assert_eq!(
        kind_from_files(["e2e/a.spec.ts", "e2e/b.spec.ts", "e2e/c.spec.ts"]),
        Some("tests")
    );
    assert_eq!(kind_from_files(Vec::<&str>::new()), None);
}

#[test]
fn the_branch_wins_over_commits_and_commits_over_files() {
    let s = |b: &[&str], c: &[&str], f: &[&str]| Signals {
        branches: b.iter().map(|x| x.to_string()).collect(),
        subjects: c.iter().map(|x| x.to_string()).collect(),
        files: f.iter().map(|x| x.to_string()).collect(),
    };
    assert_eq!(
        classify(&s(&["fix/a", "fix/a"], &["Add x"], &["README.md"])),
        ("bug", "branch")
    );
    assert_eq!(
        classify(&s(&["main"], &["Add x", "Add y", "Fix z"], &[])),
        ("feature", "commits")
    );
    assert_eq!(classify(&s(&[], &[], &["docs/a.md"])), ("docs", "files"));
    assert_eq!(
        classify(&s(&["main"], &["Tweak"], &["src/a.rs"])),
        ("other", "unmatched")
    );
    assert_eq!(classify(&s(&[], &[], &[])), ("other", "none"));
    // A tie goes to the first type in the list.
    assert_eq!(
        classify(&s(&[], &["Fix a", "Add b"], &[])),
        ("feature", "commits")
    );
}

#[test]
fn paths_are_made_relative_to_the_project() {
    assert_eq!(
        relative("/home/demo/work/atlas/src/a.rs", ROOT),
        Some("src/a.rs")
    );
    assert_eq!(
        relative("/home/demo/work/atlas/src/a.rs", "/home/demo/work/atlas/"),
        Some("src/a.rs")
    );
    assert_eq!(relative("/home/demo/work/atlas2/a.rs", ROOT), None);
    assert_eq!(relative("/home/demo/work/atlas", ROOT), None);
    assert_eq!(relative("/elsewhere/a.rs", ROOT), None);
    assert_eq!(relative("/x/a.rs", ""), None);
}

#[test]
fn languages_come_from_extensions() {
    assert_eq!(language_of("src/main.rs"), Some("Rust"));
    assert_eq!(language_of("ui/src/App.tsx"), Some("TypeScript (JSX)"));
    assert_eq!(language_of("C:\\a\\b.PY"), Some("Python"));
    assert_eq!(language_of("Dockerfile"), Some("Dockerfile"));
    assert_eq!(language_of("Cargo.toml"), Some("config"));
    assert_eq!(language_of("image.png"), None);
    assert_eq!(language_of("LICENSE"), None);
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("myaistats-stack-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn the_stack_comes_from_build_files_here_and_one_level_down() {
    let d = temp_dir("mono");
    std::fs::write(
        d.join("Cargo.toml"),
        "[workspace]\n[workspace.dependencies]\ntokio = \"1\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(d.join("ui")).unwrap();
    std::fs::write(
        d.join("ui/package.json"),
        r#"{"dependencies":{"react":"18"},"devDependencies":{"vite":"5","typescript":"5"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(d.join("node_modules/x")).unwrap();
    std::fs::write(
        d.join("node_modules/x/package.json"),
        r#"{"dependencies":{"vue":"3"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(d.join("api")).unwrap();
    std::fs::write(d.join("api/requirements.txt"), "fastapi==0.110\n# django\n").unwrap();
    let s = detect_stack(&d);
    // Frameworks first, then languages, then tools; node_modules is never looked into.
    assert_eq!(
        s,
        [
            "Tokio",
            "FastAPI",
            "React",
            "Rust",
            "Python",
            "TypeScript",
            "Node.js",
            "Vite"
        ]
    );
    assert!(detect_stack(&d.join("missing")).is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

fn ev(key: &str, session: &str, ts: i64, cost: f64) -> UsageEvent {
    let mut e = UsageEvent::new("claude_code", key, "claude-sonnet-4-5", ts);
    e.session_id = Some(session.into());
    e.project_path = Some(ROOT.into());
    e.tokens.output = 100;
    e.cost_reported = Some(cost);
    e
}

fn call(id: &str, session: &str, event: &str, kind: &str, path: &str) -> ToolCall {
    ToolCall {
        source: "claude_code".into(),
        call_id: id.into(),
        session_id: Some(session.into()),
        event_key: Some(event.into()),
        ts: T0,
        name: if kind == "edit" { "Edit" } else { "Read" }.into(),
        kind: kind.into(),
        file_path: Some(path.into()),
        input_hash: None,
    }
}

/// Three sessions: s1 edits code on a fix branch, s2 edits docs only, s3 has nothing.
fn fixture() -> crate::db::Db {
    let mut gem = ev("g1", "s4", T0, 5.0);
    gem.source = "gemini".into();
    let events = vec![
        ev("a1", "s1", T0, 3.0),
        ev("a2", "s1", T0 + 60_000, 2.0),
        ev("b1", "s2", T0 + 86_400_000, 1.0),
        ev("c1", "s3", T0, 3.0),
        gem,
    ];
    let mut db = testutil::db_with(&events, "UTC");
    let tx = db.transaction().unwrap();
    let r = |p: &str| format!("{ROOT}/{p}");
    store(
        &tx,
        &Activity {
            calls: vec![
                // a1 reads three files and edits one of them: its $3 splits over the three.
                call("1", "s1", "a1", "read", &r("src/db/mod.rs")),
                call("2", "s1", "a1", "read", &r("src/api.rs")),
                call("3", "s1", "a1", "edit", &r("src/api.rs")),
                call("4", "s1", "a1", "read", "/home/demo/.claude/CLAUDE.md"),
                // a2 edits one Rust file: all $2 on it.
                call("5", "s1", "a2", "edit", &r("src/db/mod.rs")),
                call("6", "s2", "b1", "edit", &r("docs/guide.md")),
            ],
            ..Default::default()
        },
    )
    .unwrap();
    tx.execute("INSERT INTO git_repo(id, root) VALUES(1, ?1)", [ROOT])
        .unwrap();
    for (hash, branch, subject) in [
        ("h1", "fix/pagination", "Fix pagination"),
        ("h2", "fix/pagination", "Add a test"),
    ] {
        tx.execute(
            "INSERT INTO git_commit(repo_id, hash, ts, subject, added, deleted, branch)
             VALUES(1, ?1, ?2, ?3, 10, 0, ?4)",
            rusqlite::params![hash, T0, subject, branch],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO session_commit(source, session_id, repo_id, hash, confidence, weight, share)
             VALUES('claude_code', 's1', 1, ?1, 'high', 0.5, 1.0)",
            [hash],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    db
}

fn cal() -> Calendar {
    Calendar {
        today: T0 / 86_400_000 + 1,
        week_starts_monday: true,
    }
}

#[test]
fn work_types_are_decided_per_session_and_can_be_set_by_hand() {
    let mut db = fixture();
    let f = Filters::default();
    let w = work_kinds(&db.conn, &f, CostMode::Best, Granularity::Day, cal()).unwrap();
    let row = |k: &str| w.rows.iter().find(|r| r.kind == k).unwrap().clone();
    assert_eq!(w.rows.len(), KINDS.len());
    assert_eq!((row("bug").sessions, row("bug").cost), (1, 5.0));
    assert_eq!((row("docs").sessions, row("docs").cost), (1, 1.0));
    assert_eq!(row("other").sessions, 2);
    // Every session counts once and the series add up to the cost.
    let total: f64 = w.rows.iter().map(|r| r.cost).sum();
    assert_eq!(total, 14.0);
    assert_eq!(w.buckets.len(), 2);
    assert_eq!(row("bug").series, [5.0, 0.0]);
    let sig = |s: &str| w.signals.iter().find(|x| x.0 == s).unwrap().1;
    assert_eq!((sig("branch"), sig("files"), sig("none")), (1, 1, 2));

    // A manual type wins and is reported as such; clearing it goes back to the automatic one.
    let tx = db.transaction().unwrap();
    set_session_work(&tx, "claude_code", "s3", Some("refactor")).unwrap();
    assert!(set_session_work(&tx, "claude_code", "s3", Some("nonsense")).is_err());
    tx.commit().unwrap();
    let w = work_kinds(&db.conn, &f, CostMode::Best, Granularity::Day, cal()).unwrap();
    let refactor = w.rows.iter().find(|r| r.kind == "refactor").unwrap();
    assert_eq!(
        (refactor.sessions, refactor.manual, refactor.cost),
        (1, 1, 3.0)
    );
    let one = session_work(&db.conn, "claude_code", "s3").unwrap();
    assert_eq!(
        (one.kind.as_str(), one.auto_kind.as_str(), one.manual),
        ("refactor", "other", true)
    );
    let one = session_work(&db.conn, "claude_code", "s1").unwrap();
    assert_eq!(
        (one.kind.as_str(), one.signal.as_str(), one.manual),
        ("bug", "branch", false)
    );
    let tx = db.transaction().unwrap();
    set_session_work(&tx, "claude_code", "s3", None).unwrap();
    tx.commit().unwrap();
    assert!(!session_work(&db.conn, "claude_code", "s3").unwrap().manual);
}

#[test]
fn folder_costs_split_each_request_over_its_files() {
    let db = fixture();
    let t = folders(&db.conn, &Filters::default(), CostMode::Best).unwrap();
    // Every request with a file path counts once: a1 $3, a2 $2, b1 $1.
    assert_eq!(t.cost, 6.0);
    assert_eq!(t.projects.len(), 1);
    let p = &t.projects[0];
    assert_eq!(p.name, "atlas");
    assert_eq!(p.cost, 6.0);
    assert_eq!((p.reads, p.edits), (3, 3));
    let src = p.children.iter().find(|c| c.name == "src").unwrap();
    // src/db/mod.rs: $1 of a1 + $2 of a2; src/api.rs: $1 of a1 (read and edit share it).
    assert_eq!(src.cost, 4.0);
    let db_dir = src.children.iter().find(|c| c.name == "db").unwrap();
    assert_eq!(db_dir.children[0].name, "mod.rs");
    assert_eq!(db_dir.children[0].cost, 3.0);
    assert!(db_dir.children[0].children.is_empty());
    let api = src.children.iter().find(|c| c.name == "api.rs").unwrap();
    assert_eq!((api.cost, api.reads, api.edits), (1.0, 1, 1));
    // The file outside the project folder sits under the outside node, by its folder.
    let out = p.children.iter().find(|c| c.outside).unwrap();
    assert_eq!(out.cost, 1.0);
    assert_eq!(out.children[0].name, "/home/demo/.claude");
    assert_eq!(out.children[0].children[0].name, "CLAUDE.md");
    assert_eq!(t.silent, ["gemini"]);
}

#[test]
fn many_children_fold_into_one_rest_node() {
    let mut a = Acc::default();
    for i in 0..20 {
        let k = a.kids.entry(format!("f{i:02}")).or_default();
        k.file = true;
        k.add(i as f64, true);
    }
    let n = a.node("p".into());
    assert_eq!(n.children.len(), MAX_CHILDREN);
    let rest = n.children.last().unwrap();
    assert!(rest.rest);
    // The 11 most expensive stay (19 … 9); the rest sum 0 … 8.
    assert_eq!(rest.cost, (0..9).sum::<i32>() as f64);
    assert_eq!(rest.edits, 9);
}

#[test]
fn languages_split_the_cost_of_edits() {
    let db = fixture();
    let l = languages(&db.conn, &Filters::default(), CostMode::Best).unwrap();
    // Edits only: a1's $3 goes to its one edited file, a2's $2 too, b1's $1 to Markdown.
    let rust = l.rows.iter().find(|r| r.language == "Rust").unwrap();
    assert_eq!(
        (rust.cost, rust.edits, rust.files, rust.sessions),
        (5.0, 2, 2, 1)
    );
    let md = l.rows.iter().find(|r| r.language == "Markdown").unwrap();
    assert_eq!(md.cost, 1.0);
    assert_eq!(l.rows[0].language, "Rust");
    // The project folder does not exist here, so no stack.
    assert!(l.projects.is_empty());
    assert_eq!(l.silent, ["gemini"]);
}
