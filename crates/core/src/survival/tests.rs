use std::path::PathBuf;
use std::process::Command;

use super::*;
use crate::model::UsageEvent;
use crate::testutil;

const T0: i64 = 1_772_445_600_000; // 2026-03-02 10:00 UTC
const H: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn blame_lines_are_counted_by_commit() {
    let other = "fedcba9876543210fedcba9876543210fedcba98";
    let out = format!(
        "{H} 1) fn main() {{\n^{H} 2) }}\n{other} 3) // x\nnot a blame line\n{H} 4) a b c\n"
    );
    let m = count_blame(&out);
    assert_eq!(m[key(H)], 3);
    assert_eq!(m[key(other)], 1);
    // A boundary commit is printed one character shorter.
    assert_eq!(count_blame(&format!("^{} 1) x\n", &H[..39]))[key(H)], 1);
    assert_eq!(m.len(), 2);
}

#[test]
fn numstat_skips_binaries_lockfiles_and_deletions() {
    let out =
        "12\t3\tsrc/a.rs\n-\t-\tlogo.png\n500\t0\tCargo.lock\n0\t9\tsrc/old.rs\n40\t0\tsrc/b.rs\n";
    assert_eq!(
        parse_numstat(out),
        [("src/b.rs".to_string(), 40), ("src/a.rs".to_string(), 12)]
    );
}

fn db() -> crate::db::Db {
    let mut events = Vec::new();
    for (key, session, source, project) in [
        ("e1", "s1", "claude_code", "/home/demo/atlas"),
        ("e2", "s2", "codex", "/home/demo/atlas"),
        ("e3", "s3", "claude_code", "/home/demo/billing"),
    ] {
        let mut e = UsageEvent::new(source, key, "m", T0);
        e.session_id = Some(session.into());
        e.project_path = Some(project.into());
        e.tokens.output = 1;
        events.push(e);
    }
    let mut db = testutil::db_with(&events, "UTC");
    let tx = db.transaction().unwrap();
    tx.execute(
        "INSERT INTO git_repo(id, root) VALUES(1, '/home/demo/atlas')",
        [],
    )
    .unwrap();
    for (hash, ts) in [("c1", T0), ("c2", T0), ("c3", T0 + 80 * DAY)] {
        tx.execute(
            "INSERT INTO git_commit(repo_id, hash, ts, added, deleted) VALUES(1, ?1, ?2, 100, 0)",
            rusqlite::params![hash, ts],
        )
        .unwrap();
    }
    // c1 is shared by two sessions of two tools; c2 and c3 belong to s3.
    for (s, src, hash, share) in [
        ("s1", "claude_code", "c1", 0.75),
        ("s2", "codex", "c1", 0.25),
        ("s3", "claude_code", "c2", 1.0),
        ("s3", "claude_code", "c3", 1.0),
    ] {
        tx.execute(
            "INSERT INTO session_commit(source, session_id, repo_id, hash, confidence, weight, share)
             VALUES(?1, ?2, 1, ?3, 'high', 1.0, ?4)",
            rusqlite::params![src, s, hash, share],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    db
}

#[test]
fn pending_jobs_wait_until_a_commit_is_old_enough() {
    let mut db = db();
    let now = T0 + 31 * DAY;
    let jobs = pending(&db.conn, now, 100).unwrap();
    // c1 and c2 for 7 and 30 days; c3 is too young; 90 days not yet.
    let got: Vec<(&str, i64)> = jobs.iter().map(|j| (j.hash.as_str(), j.horizon)).collect();
    assert_eq!(got, [("c1", 7), ("c2", 7), ("c1", 30), ("c2", 30)]);
    assert_eq!(jobs[0].root, "/home/demo/atlas");
    let tx = db.transaction().unwrap();
    store(
        &tx,
        &[Measured {
            repo_id: 1,
            hash: "c1".into(),
            horizon: 7,
            added: 100,
            alive: Some(90),
        }],
    )
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(pending(&db.conn, now, 100).unwrap().len(), 3);
    assert_eq!(pending(&db.conn, now, 2).unwrap().len(), 2);
}

#[test]
fn survival_weighs_commits_by_the_sessions_share() {
    let mut db = db();
    let now = T0 + 100 * DAY;
    let tx = db.transaction().unwrap();
    let m = |hash: &str, horizon: i64, alive: Option<i64>| Measured {
        repo_id: 1,
        hash: hash.into(),
        horizon,
        added: 100,
        alive,
    };
    store(
        &tx,
        &[
            m("c1", 7, Some(90)),
            m("c1", 30, Some(80)),
            m("c1", 90, Some(60)),
            m("c2", 7, Some(50)),
            m("c2", 30, None),
            m("c3", 7, Some(100)),
        ],
    )
    .unwrap();
    tx.commit().unwrap();
    let s = survival(&db.conn, &Filters::default(), now).unwrap();
    assert_eq!(s.linked, 3);
    let p7 = &s.total[0];
    // c1 counts once (0.75 + 0.25), c2 and c3 fully.
    assert_eq!(
        (p7.days, p7.added, p7.alive, p7.commits),
        (7, 300.0, 240.0, 3)
    );
    assert_eq!(p7.rate, Some(0.8));
    let p30 = &s.total[1];
    // c2 was not on the main line after 30 days; c3 is only 20 days old.
    assert_eq!(
        (p30.added, p30.alive, p30.unmerged, p30.pending),
        (100.0, 80.0, 1, 0)
    );
    let p90 = &s.total[2];
    // c2 was never measured for 90 days: pending.
    assert_eq!((p90.added, p90.alive, p90.pending), (100.0, 60.0, 1));
    // By tool: claude_code has 75% of c1, c2 and c3; codex 25% of c1.
    let codex = s.tools.iter().find(|t| t.name == "codex").unwrap();
    assert_eq!((codex.points[0].added, codex.points[0].alive), (25.0, 22.5));
    let cc = s.tools.iter().find(|t| t.name == "claude_code").unwrap();
    assert_eq!(cc.points[0].added, 275.0);
    // By project.
    assert_eq!(s.projects.len(), 2);
    let billing = s.projects.iter().find(|p| p.name == "billing").unwrap();
    assert_eq!(
        (billing.points[0].added, billing.points[0].alive),
        (200.0, 150.0)
    );
    // Filters apply to the sessions.
    let f = Filters {
        sources: vec!["codex".into()],
        ..Default::default()
    };
    let s = survival(&db.conn, &f, now).unwrap();
    assert_eq!((s.linked, s.total[0].added), (1, 25.0));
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
    fn git(&self, args: &[&str], ts: Option<i64>) -> String {
        let mut c = Command::new("git");
        c.current_dir(&self.dir)
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &self.global)
            .env("GIT_AUTHOR_NAME", "Demo")
            .env("GIT_COMMITTER_NAME", "Demo")
            .env("GIT_AUTHOR_EMAIL", "demo@example.com")
            .env("GIT_COMMITTER_EMAIL", "demo@example.com");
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
    fn write(&self, path: &str, lines: &[&str]) {
        let body: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(self.dir.join(path), body).unwrap();
    }
    fn commit(&self, msg: &str, ts: i64) -> String {
        self.git(&["add", "-A"], None);
        self.git(&["commit", "-q", "-m", msg], Some(ts));
        self.git(&["rev-parse", "HEAD"], None)
    }
}

/// Every file under `dir` with its bytes (directories map to nothing).
fn snapshot(dir: &std::path::Path) -> BTreeMap<PathBuf, Vec<u8>> {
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

#[test]
fn lines_are_counted_as_the_repository_was_n_days_later() {
    if !have_git() {
        eprintln!("git not installed; skipping");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let global = tmp.path().join("gitconfig");
    std::fs::write(&global, "").unwrap();
    let repo = Repo {
        dir: tmp.path().to_path_buf(),
        global,
    };
    repo.git(&["init", "-q", "-b", "main"], None);
    let ten: Vec<String> = (0..10).map(|i| format!("line {i}")).collect();
    let ten: Vec<&str> = ten.iter().map(String::as_str).collect();
    repo.write("a.txt", &ten);
    repo.write("Cargo.lock", &["x"; 50]);
    let a = repo.commit("Add a", T0);
    // Day 3: four of the ten lines rewritten.
    let mut v = ten.clone();
    for l in v.iter_mut().take(4) {
        *l = "changed";
    }
    repo.write("a.txt", &v);
    repo.commit("Rewrite", T0 + 3 * DAY);
    // Day 40: three more removed.
    repo.write("a.txt", &v[..7]);
    repo.commit("Trim", T0 + 40 * DAY);
    // A commit on a branch that is never merged.
    repo.git(&["checkout", "-q", "-b", "side"], None);
    repo.write("b.txt", &["b"; 5]);
    let side = repo.commit("Side", T0 + DAY);
    repo.git(&["checkout", "-q", "main"], None);
    let before = snapshot(&repo.dir);

    let job = |hash: &str, horizon: i64| Job {
        repo_id: 1,
        root: repo.dir.to_string_lossy().into_owned(),
        hash: hash.into(),
        ts: T0,
        horizon,
    };
    let got = measure(
        &[job(&a, 7), job(&a, 30), job(&a, 90), job(&side, 7)],
        Duration::from_secs(60),
    );
    let alive: Vec<(i64, i64, Option<i64>)> =
        got.iter().map(|m| (m.horizon, m.added, m.alive)).collect();
    // The lockfile is not counted; 6 lines left after 7 and 30 days, 3 after 90.
    assert_eq!(
        alive,
        [
            (7, 10, Some(6)),
            (30, 10, Some(6)),
            (90, 10, Some(3)),
            (7, 5, None)
        ]
    );
    // Nothing in the repository changed, `.git` included.
    assert!(snapshot(&repo.dir) == before, "the repository was modified");
    // A missing repository is skipped.
    let mut gone = job(&a, 7);
    gone.root = tmp.path().join("missing").to_string_lossy().into_owned();
    assert!(measure(&[gone], Duration::from_secs(5)).is_empty());
}
