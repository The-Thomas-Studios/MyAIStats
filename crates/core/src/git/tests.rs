use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;
use crate::db::Db;
use crate::query::{CostMode, Filters};

#[test]
fn pr_numbers_from_subjects() {
    assert_eq!(pr_from_subject("Add export (#42)"), Some(42));
    assert_eq!(
        pr_from_subject("Merge pull request #7 from demo/feature-y"),
        Some(7)
    );
    assert_eq!(pr_from_subject("Fix (#12) and more (#13)"), Some(13));
    assert_eq!(pr_from_subject("Fix issue #12"), None);
    assert_eq!(pr_from_subject("Odd (#12a)"), None);
}

#[test]
fn ai_trailers() {
    assert!(is_ai_trailer(
        "Co-Authored-By: Claude <claude@example.com>"
    ));
    assert!(is_ai_trailer(
        "Signed-off-by: A <a@example.com>\nAssisted-by: GitHub Copilot"
    ));
    assert!(is_ai_trailer("Claude-Session: https://example.com/s/1"));
    assert!(!is_ai_trailer(
        "Co-Authored-By: Alex Example <alex@example.com>"
    ));
    assert!(!is_ai_trailer(
        "Reviewed-by: Claude Example <claude@example.com>"
    ));
    // A word that only contains an assistant's name is not a match.
    assert!(!is_ai_trailer(
        "Co-Authored-By: Camping Club <club@example.com>"
    ));
}

#[test]
fn lockfiles_and_generated_files_are_excluded() {
    for p in [
        "Cargo.lock",
        "ui/pnpm-lock.yaml",
        "web/package-lock.json",
        "go.sum",
        "dist/app.js",
        "ui/node_modules/x/index.js",
        "assets/app.min.js",
        "src/__snapshots__/a.snap",
        "api/types.generated.ts",
        "proto/a.pb.go",
    ] {
        assert!(is_excluded(p), "{p}");
    }
    for p in ["src/main.rs", "README.md", "ui/src/App.tsx", "builder/x.rs"] {
        assert!(!is_excluded(p), "{p}");
    }
}

#[test]
fn log_parsing_keeps_own_commits_and_filters_lines() {
    let out = "\u{1e}aaa\u{1f}1700000000\u{1f}Demo@example.com\u{1f}Add export (#42)\u{1f}Co-Authored-By: Claude <claude@example.com>\n\u{1d}\n\n10\t2\tsrc/a.rs\n500\t20\tCargo.lock\n-\t-\tlogo.png\n\
\u{1e}bbb\u{1f}1700000100\u{1f}other@example.com\u{1f}Other\u{1f}\u{1d}\n\n3\t3\tsrc/b.rs\n\
\u{1e}ccc\u{1f}1700000200\u{1f}demo@example.com\u{1f}Docs\u{1f}\u{1d}\n\n4\t0\tdocs/x.md\n";
    let c = parse_log(out, "demo@example.com", false);
    assert_eq!(c.len(), 2);
    assert_eq!(
        (
            c[0].hash.as_str(),
            c[0].ts,
            c[0].added,
            c[0].deleted,
            c[0].pr,
            c[0].ai_trailer
        ),
        ("aaa", 1_700_000_000_000, 10, 2, Some(42), true)
    );
    assert_eq!(c[0].subject.as_deref(), Some("Add export (#42)"));
    assert_eq!((c[1].added, c[1].ai_trailer), (4, false));
    let hidden = parse_log(out, "demo@example.com", true);
    assert!(hidden.iter().all(|c| c.subject.is_none()));
    // The PR number is still read when subjects are hidden.
    assert_eq!(hidden[0].pr, Some(42));
}

#[test]
fn link_splits_by_lines_and_active_time() {
    let m = 60_000;
    let s = [
        LinkSession {
            start: 0,
            end: 30 * m,
            active_ms: 20 * m,
        },
        LinkSession {
            start: 170 * m,
            end: 190 * m,
            active_ms: 15 * m,
        },
        LinkSession {
            start: 175 * m,
            end: 185 * m,
            active_ms: 5 * m,
        },
    ];
    let c = [
        LinkCommit {
            ts: 10 * m,
            lines: 10,
            ai_trailer: true,
        },
        LinkCommit {
            ts: 60 * m, // exactly end + 30 min: still in
            lines: 30,
            ai_trailer: false,
        },
        LinkCommit {
            ts: 61 * m, // one minute too late
            lines: 30,
            ai_trailer: false,
        },
        LinkCommit {
            ts: 180 * m,
            lines: 0,
            ai_trailer: false,
        },
        LinkCommit {
            ts: 181 * m,
            lines: 0,
            ai_trailer: false,
        },
    ];
    let mut l = link(&s, &c);
    l.sort_by_key(|l| (l.session, l.commit));
    let got: Vec<(usize, usize, bool, f64, f64)> = l
        .iter()
        .map(|l| (l.session, l.commit, l.high, l.weight, l.share))
        .collect();
    assert_eq!(
        got,
        vec![
            (0, 0, true, 0.25, 1.0),
            (0, 1, false, 0.75, 1.0),
            // No changed lines: the session's cost is split evenly.
            (1, 3, false, 0.5, 0.75),
            (1, 4, false, 0.5, 0.75),
            (2, 3, false, 0.5, 0.25),
            (2, 4, false, 0.5, 0.25),
        ]
    );
}

// ------------------------------------------------------------------ real repository

fn have_git() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

struct Repo {
    dir: PathBuf,
    global: PathBuf,
}

impl Repo {
    fn git(&self, args: &[&str], ts: Option<i64>, email: &str) -> String {
        let mut c = Command::new("git");
        c.current_dir(&self.dir)
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &self.global)
            .env("GIT_AUTHOR_NAME", "Demo")
            .env("GIT_COMMITTER_NAME", "Demo")
            .env("GIT_AUTHOR_EMAIL", email)
            .env("GIT_COMMITTER_EMAIL", email);
        if let Some(t) = ts {
            let d = format!("@{} +0000", t / 1000);
            c.env("GIT_AUTHOR_DATE", &d).env("GIT_COMMITTER_DATE", &d);
        }
        let out = c.output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn write(&self, path: &str, lines: usize) {
        let p = self.dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let body: String = (0..lines).map(|i| format!("line {i}\n")).collect();
        std::fs::write(p, body).unwrap();
    }

    fn commit(&self, msg: &str, ts: i64, email: &str) {
        self.git(&["add", "-A"], None, email);
        self.git(&["commit", "-q", "-m", msg], Some(ts), email);
    }
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                out.insert(p.clone(), Vec::new());
                stack.push(p);
            } else {
                out.insert(p.clone(), std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

const DEMO: &str = "demo@example.com";

#[test]
fn links_commits_of_a_real_repo_without_touching_it() {
    if !have_git() {
        eprintln!("git not installed; skipping");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let global = tmp.path().join("gitconfig");
    std::fs::write(&global, "").unwrap();
    let dir = tmp.path().join("project-a");
    std::fs::create_dir_all(&dir).unwrap();
    let repo = Repo { dir, global };
    repo.git(&["init", "-q", "-b", "main"], None, DEMO);
    repo.git(&["config", "user.email", DEMO], None, DEMO);

    let m = 60_000;
    let t0 = 1_772_445_600_000; // 2026-03-02 10:00 UTC
    repo.write("a.txt", 10);
    repo.write("sub/keep.txt", 0);
    repo.commit(
        "Add a\n\nCo-Authored-By: Claude <claude@example.com>",
        t0 + 10 * m,
        DEMO,
    );
    repo.write("c-other.txt", 7);
    repo.commit("Someone else", t0 + 20 * m, "other@example.com");
    repo.write("b.txt", 30);
    repo.write("Cargo.lock", 500);
    repo.commit("Add b", t0 + 40 * m, DEMO);
    repo.git(&["checkout", "-q", "-b", "feature/x"], None, DEMO);
    repo.write("sub/e.txt", 20);
    repo.commit("Add export (#42)", t0 + 180 * m, DEMO);
    repo.git(&["checkout", "-q", "main"], None, DEMO);
    repo.git(&["checkout", "-q", "-b", "feature/y"], None, DEMO);
    repo.write("f.txt", 5);
    repo.commit("Tweak styles", t0 + 183 * m, DEMO);
    repo.git(&["checkout", "-q", "main"], None, DEMO);
    repo.git(
        &[
            "merge",
            "-q",
            "--no-ff",
            "feature/y",
            "-m",
            "Merge pull request #7 from demo/feature-y",
        ],
        Some(t0 + 186 * m),
        DEMO,
    );
    repo.write("d.txt", 3);
    repo.commit("Later", t0 + 300 * m, DEMO);
    let root = repo.git(&["rev-parse", "--show-toplevel"], None, DEMO);

    let mut db = Db::open_in_memory().unwrap();
    {
        let tx = db.transaction().unwrap();
        let mut ins = tx
            .prepare(
                "INSERT INTO session(source, session_id, machine, start_ts, end_ts, duration_ms,
                    active_ms, events, input, output, reasoning, cache_read, cache_write_5m,
                    cache_write_1h, total_tokens, cost_api, cost_reported, cost_best, main_model,
                    project_path, project_name, start_day)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?5 - ?4, ?6, 1, 1, 1, 0, 0, 0, 0, 2, ?7, 0, ?7,
                    'claude-sonnet-4-5', ?8, 'project-a', 20514)",
            )
            .unwrap();
        let sub = format!("{root}/sub");
        type Row<'a> = (&'a str, &'a str, &'a str, i64, i64, i64, f64, &'a str);
        let rows: [Row; 4] = [
            ("claude_code", "s1", "", t0, t0 + 30 * m, 20 * m, 4.0, &root),
            (
                "codex",
                "s2",
                "",
                t0 + 170 * m,
                t0 + 190 * m,
                15 * m,
                3.0,
                &sub,
            ),
            (
                "claude_code",
                "s3",
                "",
                t0 + 175 * m,
                t0 + 185 * m,
                5 * m,
                1.0,
                &root,
            ),
            // Imported from another machine: never linked.
            (
                "claude_code",
                "s4",
                "laptop",
                t0,
                t0 + 30 * m,
                20 * m,
                9.0,
                &root,
            ),
        ];
        for r in rows {
            ins.execute(rusqlite::params![r.0, r.1, r.2, r.3, r.4, r.5, r.6, r.7])
                .unwrap();
        }
        drop(ins);
        tx.commit().unwrap();
    }

    let before = snapshot(&repo.dir);
    let p = plan(&db.conn).unwrap();
    let scans = collect(&p, false, false);
    assert_eq!(scans.len(), 1);
    let tx = db.transaction().unwrap();
    let rep = store(&tx, &scans, t0).unwrap();
    tx.commit().unwrap();
    let after = snapshot(&repo.dir);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    assert!(before == after, "the repository changed during the scan");

    // A, B, E, F and "Later" are ours; the other author's commit and the merge are not stored.
    assert_eq!(rep.commits, 5);
    let s = code_stats(&db.conn, &Filters::default(), CostMode::Api).unwrap();
    assert_eq!(s.commits, 4);
    assert_eq!(s.lines, 10 + 30 + 20 + 5);
    assert!((s.linked_cost - 8.0).abs() < 1e-9);
    assert!((s.total_cost - 17.0).abs() < 1e-9);
    assert_eq!((s.linked_sessions, s.sessions), (3, 4));
    assert!((s.cost_per_commit.unwrap() - 2.0).abs() < 1e-9);
    assert!((s.cost_per_line.unwrap() - 8.0 / 65.0).abs() < 1e-9);
    assert_eq!(s.prs, 2);
    assert!((s.cost_per_pr.unwrap() - 2.0).abs() < 1e-9);
    let by_subject = |sub: &str| {
        s.recent
            .iter()
            .find(|c| c.subject.as_deref() == Some(sub))
            .unwrap()
    };
    let a = by_subject("Add a");
    assert_eq!(
        (a.confidence.as_str(), a.added, a.branch.as_deref()),
        ("high", 10, Some("main"))
    );
    assert!((a.cost - 1.0).abs() < 1e-9);
    let b = by_subject("Add b");
    assert_eq!((b.confidence.as_str(), b.added), ("medium", 30));
    assert!((b.cost - 3.0).abs() < 1e-9);
    let e = by_subject("Add export (#42)");
    assert_eq!(
        (e.pr, e.branch.as_deref(), e.sessions),
        (Some(42), Some("feature/x"), 2)
    );
    assert!((e.cost - 3.2).abs() < 1e-9);
    let f = by_subject("Tweak styles");
    assert_eq!((f.pr, f.branch.as_deref()), (Some(7), Some("feature/y")));
    assert!((f.cost - 0.8).abs() < 1e-9);
    let pr42 = s.features.iter().find(|x| x.pr == Some(42)).unwrap();
    assert_eq!((pr42.commits, pr42.sessions, pr42.lines), (1, 2, 20));
    let main = s
        .features
        .iter()
        .find(|x| x.branch.as_deref() == Some("main"))
        .unwrap();
    assert!((main.cost - 4.0).abs() < 1e-9);
    assert_eq!(main.title.as_deref(), Some("Add b"));

    let s2 = session_commits(&db.conn, "codex", "s2", CostMode::Api).unwrap();
    let got: Vec<(f64, f64)> = s2.iter().map(|c| (c.cost, c.share)).collect();
    assert_eq!(got.len(), 2);
    assert!((got[0].0 - 2.4).abs() < 1e-9 && (got[0].1 - 0.75).abs() < 1e-9);
    assert!((got[1].0 - 0.6).abs() < 1e-9 && (got[1].1 - 0.75).abs() < 1e-9);

    // Search finds sessions by commit subject.
    let q = crate::query::SessionQuery {
        search: Some("export".into()),
        ..Default::default()
    };
    let page = crate::query::sessions(&db.conn, &Filters::default(), CostMode::Api, &q).unwrap();
    assert_eq!(page.total, 2);

    // A second sync with unchanged refs reuses the stored commits.
    let p = plan(&db.conn).unwrap();
    let again = collect(&p, false, false);
    assert!(again[0].commits.is_none());

    // Hiding subjects drops them at once.
    let tx = db.transaction().unwrap();
    set_hide_subjects(&tx, true).unwrap();
    tx.commit().unwrap();
    let n: i64 = db
        .conn
        .query_row(
            "SELECT count(*) FROM git_commit WHERE subject IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0);
    assert_eq!(snapshot(&repo.dir), before);
}
