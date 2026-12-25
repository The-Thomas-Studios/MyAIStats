//! Link sessions to the git commits they produced (F1).
//!
//! Strictly read-only towards repositories: only `rev-parse`, `config --get`, `for-each-ref`,
//! `log` and `rev-list` run, always with `GIT_OPTIONAL_LOCKS=0` and `--no-optional-locks`, and the
//! branch reflogs are read as plain files. Nothing fetches, gcs, checks out or writes.
//!
//! Only the user's own commits (author e-mail = the repository's `user.email`) are stored, and
//! for each only the hash, commit time, first subject line (dropped when commit messages are
//! hidden), PR number, branch, whether it carries an AI trailer and the changed line counts
//! without lockfiles and generated files.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;
use ts_rs::TS;

use crate::db::Db;
use crate::query::{CostMode, Filters, Where};

/// A commit counts for a session from its start until 30 minutes after its last request.
pub const WINDOW_AFTER_MS: i64 = 30 * 60_000;
/// Commits are read from one day before the earliest session in the repository.
const LOOKBACK_MS: i64 = 24 * 3_600_000;
const MAX_REPOS: usize = 300;
const MAX_MERGES: usize = 500;
const MAX_REFLOG_BYTES: u64 = 8 << 20;

// ------------------------------------------------------------------------------- git access

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let mut c = Command::new("git");
    c.arg("-C")
        .arg(dir)
        .arg("--no-optional-locks")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "log.showSignature=false",
            "-c",
            "color.ui=false",
        ])
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("LC_ALL", "C")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = c.output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Run git read-only in `dir` (same settings as the git link); `None` on any failure.
pub(crate) fn run(dir: &Path, args: &[&str]) -> Option<String> {
    git(dir, args)
}

/// Normalise a path for prefix comparison: forward slashes, no trailing slash, and
/// case-insensitive on Windows.
pub fn norm(p: &str) -> String {
    let s = p.replace('\\', "/");
    let s = s.trim_end_matches('/').to_string();
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

fn repo_root(dir: &Path) -> Option<String> {
    let out = git(dir, &["rev-parse", "--show-toplevel"])?;
    let root = out.trim();
    (!root.is_empty()).then(|| root.to_string())
}

fn user_email(root: &Path) -> Option<String> {
    let out = git(root, &["config", "--get", "user.email"])?;
    let e = out.trim().to_lowercase();
    (!e.is_empty()).then_some(e)
}

/// A fingerprint of every ref; when it is unchanged the stored commits are reused.
fn refs_state(root: &Path) -> Option<String> {
    let out = git(root, &["for-each-ref", "--format=%(objectname) %(refname)"])?;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in out.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    Some(format!("{h:016x}"))
}

fn common_dir(root: &Path) -> Option<PathBuf> {
    let out = git(root, &["rev-parse", "--git-common-dir"])?;
    let p = PathBuf::from(out.trim());
    Some(if p.is_absolute() { p } else { root.join(p) })
}

// ------------------------------------------------------------------------------- parsing

#[derive(Debug, Clone, PartialEq)]
pub struct GitCommit {
    pub hash: String,
    /// Commit time, UTC ms.
    pub ts: i64,
    pub subject: Option<String>,
    pub added: i64,
    pub deleted: i64,
    pub pr: Option<i64>,
    pub branch: Option<String>,
    pub ai_trailer: bool,
}

/// Lockfiles, minified bundles, snapshots, vendored and generated code don't count as changed
/// lines.
pub fn is_excluded(path: &str) -> bool {
    let p = path.replace('\\', "/").to_lowercase();
    let p = p.trim_matches(|c| c == '{' || c == '}');
    let name = p.rsplit('/').next().unwrap_or(p);
    const NAMES: [&str; 18] = [
        "package-lock.json",
        "npm-shrinkwrap.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "cargo.lock",
        "go.sum",
        "poetry.lock",
        "pipfile.lock",
        "composer.lock",
        "gemfile.lock",
        "bun.lockb",
        "bun.lock",
        "uv.lock",
        "flake.lock",
        "packages.lock.json",
        "podfile.lock",
        "pubspec.lock",
        "mix.lock",
    ];
    const SUFFIXES: [&str; 10] = [
        ".lock",
        ".min.js",
        ".min.css",
        ".map",
        ".snap",
        ".pb.go",
        "_pb2.py",
        ".g.dart",
        ".freezed.dart",
        ".designer.cs",
    ];
    const DIRS: [&str; 9] = [
        "node_modules/",
        "vendor/",
        "dist/",
        "build/",
        "target/",
        "__snapshots__/",
        "generated/",
        ".next/",
        "third_party/",
    ];
    NAMES.contains(&name)
        || SUFFIXES.iter().any(|s| name.ends_with(s))
        || name.contains(".generated.")
        || DIRS
            .iter()
            .any(|d| p.starts_with(d) || p.contains(&format!("/{d}")))
}

/// `Fix login (#123)` → 123; `Merge pull request #45 from …` → 45.
pub fn pr_from_subject(s: &str) -> Option<i64> {
    if let Some(rest) = s.strip_prefix("Merge pull request #") {
        let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        return n.parse().ok();
    }
    let i = s.rfind("(#")?;
    let rest = &s[i + 2..];
    let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!n.is_empty() && rest[n.len()..].starts_with(')'))
        .then(|| n.parse().ok())
        .flatten()
}

/// A trailer naming an AI assistant (`Co-Authored-By: Claude …`, `Assisted-by: Copilot`, …).
pub fn is_ai_trailer(trailers: &str) -> bool {
    const KEYS: [&str; 6] = [
        "co-authored-by:",
        "assisted-by:",
        "generated-by:",
        "ai-assisted:",
        "claude-session:",
        "co-developed-by:",
    ];
    const NAMES: [&str; 13] = [
        "claude",
        "anthropic",
        "codex",
        "openai",
        "chatgpt",
        "copilot",
        "cursor",
        "gemini",
        "aider",
        "windsurf",
        "devin",
        "opencode",
        "amp",
    ];
    trailers.lines().any(|l| {
        let l = l.trim().to_lowercase();
        KEYS.iter().any(|k| l.starts_with(k))
            && (l.starts_with("claude-session:")
                || l.starts_with("ai-assisted:")
                || NAMES.iter().any(|n| {
                    l.split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|w| w == *n)
                }))
    })
}

const LOG_FORMAT: &str =
    "--format=%x1e%H%x1f%ct%x1f%ae%x1f%s%x1f%(trailers:only=true,unfold=true)%x1d";

/// Parse `git log --numstat` output in [`LOG_FORMAT`], keeping only commits by `email`.
pub fn parse_log(out: &str, email: &str, hide_subjects: bool) -> Vec<GitCommit> {
    let mut commits = Vec::new();
    for rec in out.split('\u{1e}').skip(1) {
        let Some((head, rest)) = rec.split_once('\u{1d}') else {
            continue;
        };
        let f: Vec<&str> = head.splitn(5, '\u{1f}').collect();
        if f.len() < 5 || !f[2].trim().eq_ignore_ascii_case(email) {
            continue;
        }
        let Ok(secs) = f[1].trim().parse::<i64>() else {
            continue;
        };
        let (mut added, mut deleted) = (0, 0);
        for line in rest.lines() {
            let mut it = line.splitn(3, '\t');
            let (Some(a), Some(d), Some(path)) = (it.next(), it.next(), it.next()) else {
                continue;
            };
            // Binary files show `-`.
            let (Ok(a), Ok(d)) = (a.parse::<i64>(), d.parse::<i64>()) else {
                continue;
            };
            if !is_excluded(path) {
                added += a;
                deleted += d;
            }
        }
        let subject = f[3].trim();
        commits.push(GitCommit {
            hash: f[0].trim().to_string(),
            ts: secs * 1000,
            subject: (!hide_subjects).then(|| subject.chars().take(200).collect()),
            added,
            deleted,
            pr: pr_from_subject(subject),
            branch: None,
            ai_trailer: is_ai_trailer(f[4]),
        });
    }
    commits
}

/// Branch of each commit from the branch reflogs (`logs/refs/heads/**`), read as files.
fn reflog_branches(common: &Path) -> HashMap<String, String> {
    let mut out: HashMap<String, String> = HashMap::new();
    let base = common.join("logs").join("refs").join("heads");
    let mut stack = vec![base.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                stack.push(p);
                continue;
            }
            if e.metadata().map(|m| m.len()).unwrap_or(0) > MAX_REFLOG_BYTES {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            let branch = p
                .strip_prefix(&base)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let main = |b: &str| matches!(b, "main" | "master" | "trunk" | "develop");
            for line in text.lines() {
                let Some((meta, msg)) = line.split_once('\t') else {
                    continue;
                };
                if !(msg.starts_with("commit") || msg.starts_with("cherry-pick")) {
                    continue;
                }
                let Some(new) = meta.split(' ').nth(1) else {
                    continue;
                };
                match out.get(new) {
                    // A feature branch beats the default branch it was later merged into.
                    Some(old) if !main(old) || main(&branch) => {}
                    _ => {
                        out.insert(new.to_string(), branch.clone());
                    }
                }
            }
        }
    }
    out
}

/// PR numbers of commits that came in through `Merge pull request #N` merges.
fn merge_prs(root: &Path, since_s: i64) -> HashMap<String, i64> {
    let mut out = HashMap::new();
    let Some(log) = git(
        root,
        &[
            "log",
            "--all",
            "--merges",
            &format!("--since=@{since_s}"),
            "--format=%H%x1f%P%x1f%s",
        ],
    ) else {
        return out;
    };
    for line in log.lines().take(MAX_MERGES) {
        let f: Vec<&str> = line.splitn(3, '\u{1f}').collect();
        if f.len() < 3 {
            continue;
        }
        let Some(pr) = pr_from_subject(f[2]) else {
            continue;
        };
        let parents: Vec<&str> = f[1].split(' ').collect();
        if parents.len() < 2 {
            continue;
        }
        let range = format!("{}..{}", parents[0], parents[1]);
        if let Some(list) = git(root, &["rev-list", "--no-merges", &range]) {
            for h in list.lines() {
                out.entry(h.trim().to_string()).or_insert(pr);
            }
        }
    }
    out
}

/// Read the user's commits of one repository since `since_ms`.
pub fn read_commits(
    root: &Path,
    email: &str,
    since_ms: i64,
    hide_subjects: bool,
) -> Option<Vec<GitCommit>> {
    let since_s = since_ms.div_euclid(1000);
    let out = git(
        root,
        &[
            "log",
            "--all",
            "--no-merges",
            &format!("--since=@{since_s}"),
            "--numstat",
            LOG_FORMAT,
        ],
    )?;
    let mut commits = parse_log(&out, email, hide_subjects);
    let branches = common_dir(root)
        .map(|c| reflog_branches(&c))
        .unwrap_or_default();
    let prs = merge_prs(root, since_s);
    for c in &mut commits {
        c.branch = branches.get(&c.hash).cloned();
        if c.pr.is_none() {
            c.pr = prs.get(&c.hash).copied();
        }
    }
    Some(commits)
}

// ------------------------------------------------------------------------------- attribution

#[derive(Debug, Clone)]
pub struct LinkSession {
    pub start: i64,
    pub end: i64,
    pub active_ms: i64,
}

#[derive(Debug, Clone)]
pub struct LinkCommit {
    pub ts: i64,
    pub lines: i64,
    pub ai_trailer: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub session: usize,
    pub commit: usize,
    pub high: bool,
    /// Share of the session's cost given to this commit (by changed lines).
    pub weight: f64,
    /// Share of the commit credited to this session (by active time).
    pub share: f64,
}

/// Attribute commits to sessions of one repository: a commit belongs to every session whose
/// window `[start, end + 30 min]` contains it. One session with several commits splits its cost
/// by changed lines (evenly when none changed); several sessions on one commit split the commit
/// by active time (evenly when none was recorded). Commits with an AI trailer are high
/// confidence, the others medium.
pub fn link(sessions: &[LinkSession], commits: &[LinkCommit]) -> Vec<Link> {
    let mut order: Vec<usize> = (0..commits.len()).collect();
    order.sort_by_key(|&i| commits[i].ts);
    let mut links = Vec::new();
    for (si, s) in sessions.iter().enumerate() {
        let lo = order.partition_point(|&i| commits[i].ts < s.start);
        let hi = order.partition_point(|&i| commits[i].ts <= s.end + WINDOW_AFTER_MS);
        let mine = &order[lo..hi];
        let lines: i64 = mine.iter().map(|&i| commits[i].lines.max(0)).sum();
        for &ci in mine {
            let weight = if lines > 0 {
                commits[ci].lines.max(0) as f64 / lines as f64
            } else {
                1.0 / mine.len() as f64
            };
            links.push(Link {
                session: si,
                commit: ci,
                high: commits[ci].ai_trailer,
                weight,
                share: 0.0,
            });
        }
    }
    let mut by_commit: HashMap<usize, (i64, usize)> = HashMap::new();
    for l in &links {
        let e = by_commit.entry(l.commit).or_default();
        e.0 += sessions[l.session].active_ms.max(0);
        e.1 += 1;
    }
    for l in &mut links {
        let (active, n) = by_commit[&l.commit];
        l.share = if active > 0 {
            sessions[l.session].active_ms.max(0) as f64 / active as f64
        } else {
            1.0 / n as f64
        };
    }
    links
}

type Key = (String, String);
/// (repository id, PR, branch when there is no PR).
type FeatureKey = (i64, Option<i64>, Option<String>);

/// Rebuild `session_commit` from the stored repositories, commits and sessions. Returns the
/// sessions whose links changed.
pub fn attribute(tx: &Transaction) -> Result<Vec<Key>> {
    let before = linked_sessions(tx)?;
    let mut repos: Vec<(i64, String)> = {
        let mut st = tx.prepare("SELECT id, root FROM git_repo")?;
        let rows = st
            .query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, norm(&r.get::<_, String>(1)?)))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };
    // Longest root first, so nested repositories win.
    repos.sort_by_key(|(_, root)| std::cmp::Reverse(root.len()));
    let mut sessions: BTreeMap<i64, (Vec<Key>, Vec<LinkSession>)> = BTreeMap::new();
    {
        let mut st = tx.prepare(
            "SELECT source, session_id, project_path, start_ts, end_ts, active_ms FROM session
             WHERE machine = '' AND project_path IS NOT NULL",
        )?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let path = norm(&r.get::<_, String>(2)?);
            let Some((id, _)) = repos
                .iter()
                .find(|(_, root)| path == *root || path.starts_with(&format!("{root}/")))
            else {
                continue;
            };
            let e = sessions.entry(*id).or_default();
            e.0.push((r.get(0)?, r.get(1)?));
            e.1.push(LinkSession {
                start: r.get(3)?,
                end: r.get(4)?,
                active_ms: r.get(5)?,
            });
        }
    }
    tx.execute("DELETE FROM session_commit", [])?;
    let mut ins = tx.prepare_cached(
        "INSERT INTO session_commit(source, session_id, repo_id, hash, confidence, weight, share)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    let mut sel = tx.prepare_cached(
        "SELECT hash, ts, added + deleted, ai_trailer FROM git_commit WHERE repo_id = ?1",
    )?;
    for (repo, (keys, sess)) in &sessions {
        let mut hashes = Vec::new();
        let commits: Vec<LinkCommit> = sel
            .query_map([repo], |r| {
                hashes.push(r.get::<_, String>(0)?);
                Ok(LinkCommit {
                    ts: r.get(1)?,
                    lines: r.get(2)?,
                    ai_trailer: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        for l in link(sess, &commits) {
            let k = &keys[l.session];
            ins.execute(params![
                k.0,
                k.1,
                repo,
                hashes[l.commit],
                if l.high { "high" } else { "medium" },
                l.weight,
                l.share
            ])?;
        }
    }
    let after = linked_sessions(tx)?;
    let mut changed: Vec<Key> = before.symmetric_difference(&after).cloned().collect();
    // Sessions that stayed linked may have different commits; re-index them all (cheap).
    changed.extend(after.intersection(&before).cloned());
    Ok(changed)
}

fn linked_sessions(conn: &Connection) -> Result<HashSet<Key>> {
    let mut st = conn.prepare("SELECT DISTINCT source, session_id FROM session_commit")?;
    let rows = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

// ------------------------------------------------------------------------------- sync

/// What `collect` needs from the database.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// Local project folders → earliest session start there.
    pub paths: BTreeMap<String, i64>,
    /// Stored repositories: root → (refs fingerprint, user e-mail).
    pub repos: HashMap<String, (Option<String>, Option<String>)>,
}

pub fn plan(conn: &Connection) -> Result<Plan> {
    let mut p = Plan::default();
    let mut st = conn.prepare(
        "SELECT project_path, min(start_ts) FROM session
         WHERE machine = '' AND project_path IS NOT NULL AND project_path != ''
         GROUP BY project_path",
    )?;
    for r in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (path, start) = r?;
        p.paths.insert(path, start);
    }
    let mut st = conn.prepare("SELECT root, head, user_email FROM git_repo")?;
    for r in st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })? {
        let (root, head, email) = r?;
        p.repos.insert(root, (head, email));
    }
    Ok(p)
}

#[derive(Debug, Clone)]
pub struct RepoScan {
    pub root: String,
    pub email: Option<String>,
    pub state: Option<String>,
    /// `None` = refs unchanged, keep the stored commits.
    pub commits: Option<Vec<GitCommit>>,
}

/// Run git for every repository behind the session folders. Folders that no longer exist or
/// are not inside a repository are skipped.
pub fn collect(plan: &Plan, hide_subjects: bool, force: bool) -> Vec<RepoScan> {
    let mut roots: BTreeMap<String, i64> = BTreeMap::new();
    let mut seen_dirs: HashMap<PathBuf, Option<String>> = HashMap::new();
    for (path, start) in &plan.paths {
        let dir = PathBuf::from(path);
        if !dir.is_dir() {
            continue;
        }
        let root = seen_dirs
            .entry(dir.clone())
            .or_insert_with(|| repo_root(&dir))
            .clone();
        if let Some(root) = root {
            let e = roots.entry(root).or_insert(*start);
            *e = (*e).min(*start);
        }
        if roots.len() >= MAX_REPOS {
            break;
        }
    }
    let mut out = Vec::new();
    for (root, start) in roots {
        let rp = Path::new(&root);
        let email = user_email(rp);
        let state = refs_state(rp);
        let stored = plan.repos.get(&root);
        let unchanged =
            !force && state.is_some() && stored.is_some_and(|(h, e)| *h == state && *e == email);
        let commits = if unchanged {
            None
        } else {
            Some(match &email {
                Some(e) => {
                    read_commits(rp, e, start - LOOKBACK_MS, hide_subjects).unwrap_or_default()
                }
                None => Vec::new(),
            })
        };
        out.push(RepoScan {
            root,
            email,
            state,
            commits,
        });
    }
    out
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncReport {
    pub repos: usize,
    pub commits: usize,
    pub links: usize,
}

/// Store what `collect` found, drop repositories no longer behind any session, and re-link.
pub fn store(tx: &Transaction, scans: &[RepoScan], now: i64) -> Result<SyncReport> {
    let keep: HashSet<&str> = scans.iter().map(|s| s.root.as_str()).collect();
    let stored: Vec<(i64, String)> = {
        let mut st = tx.prepare("SELECT id, root FROM git_repo")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    for (id, root) in stored {
        if !keep.contains(root.as_str()) {
            tx.execute("DELETE FROM git_commit WHERE repo_id = ?1", [id])?;
            tx.execute("DELETE FROM code_survival WHERE repo_id = ?1", [id])?;
            tx.execute("DELETE FROM git_repo WHERE id = ?1", [id])?;
        }
    }
    for s in scans {
        tx.execute(
            "INSERT INTO git_repo(root, user_email, scanned_at, head) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(root) DO UPDATE SET user_email = excluded.user_email,
                scanned_at = excluded.scanned_at, head = excluded.head",
            params![s.root, s.email, now, s.state],
        )?;
        let id: i64 = tx.query_row("SELECT id FROM git_repo WHERE root = ?1", [&s.root], |r| {
            r.get(0)
        })?;
        if let Some(commits) = &s.commits {
            tx.execute("DELETE FROM git_commit WHERE repo_id = ?1", [id])?;
            let mut ins = tx.prepare_cached(
                "INSERT OR REPLACE INTO git_commit(repo_id, hash, ts, subject, added, deleted, pr, branch, ai_trailer)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for c in commits {
                ins.execute(params![
                    id,
                    c.hash,
                    c.ts,
                    c.subject,
                    c.added,
                    c.deleted,
                    c.pr,
                    c.branch,
                    c.ai_trailer
                ])?;
            }
        }
    }
    let changed = attribute(tx)?;
    Db::refresh_search(tx, &changed)?;
    crate::tags::apply_rules_if_any(tx)?;
    let commits: i64 = tx.query_row("SELECT count(*) FROM git_commit", [], |r| r.get(0))?;
    let links: i64 = tx.query_row("SELECT count(*) FROM session_commit", [], |r| r.get(0))?;
    Ok(SyncReport {
        repos: scans.len(),
        commits: commits as usize,
        links: links as usize,
    })
}

/// Hide or show commit subjects. Hiding drops the stored ones at once; showing them again
/// needs a re-read, so the refs fingerprints are cleared.
pub fn set_hide_subjects(tx: &Transaction, hide: bool) -> Result<()> {
    if hide {
        tx.execute("UPDATE git_commit SET subject = NULL", [])?;
    } else {
        tx.execute("UPDATE git_repo SET head = NULL", [])?;
    }
    let keys: Vec<Key> = linked_sessions(tx)?.into_iter().collect();
    Db::refresh_search(tx, &keys)?;
    Ok(())
}

/// Forget everything read from git (the feature was turned off).
pub fn clear(tx: &Transaction) -> Result<()> {
    let keys: Vec<Key> = linked_sessions(tx)?.into_iter().collect();
    tx.execute_batch(
        "DELETE FROM session_commit; DELETE FROM code_survival; DELETE FROM git_commit;
         DELETE FROM git_repo;",
    )?;
    Db::refresh_search(tx, &keys)?;
    crate::tags::apply_rules_if_any(tx)?;
    Ok(())
}

// ------------------------------------------------------------------------------- queries

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CommitRow {
    /// Last folder name of the repository root.
    pub repo: String,
    pub hash: String,
    pub ts: i64,
    #[ts(optional)]
    pub subject: Option<String>,
    pub added: i64,
    pub deleted: i64,
    #[ts(optional)]
    pub pr: Option<i64>,
    #[ts(optional)]
    pub branch: Option<String>,
    /// `high` (AI trailer) or `medium`.
    pub confidence: String,
    pub cost: f64,
    /// Sessions linked to the commit (within the filters).
    pub sessions: i64,
    /// For a session's commit list: the session's share of the commit (by active time).
    pub share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Feature {
    pub repo: String,
    #[ts(optional)]
    pub pr: Option<i64>,
    #[ts(optional)]
    pub branch: Option<String>,
    /// Subject of the feature's most expensive commit.
    #[ts(optional)]
    pub title: Option<String>,
    pub cost: f64,
    pub commits: i64,
    pub lines: i64,
    pub sessions: i64,
    pub first_ts: i64,
    pub last_ts: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RepoInfo {
    pub name: String,
    pub root: String,
    pub has_email: bool,
    pub commits: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeStats {
    pub repos: Vec<RepoInfo>,
    pub commits: i64,
    pub prs: i64,
    pub lines: i64,
    /// Cost of the linked share of sessions.
    pub linked_cost: f64,
    /// Cost of all sessions within the filters.
    pub total_cost: f64,
    pub linked_sessions: i64,
    pub sessions: i64,
    #[ts(optional)]
    pub cost_per_commit: Option<f64>,
    #[ts(optional)]
    pub cost_per_pr: Option<f64>,
    #[ts(optional)]
    pub cost_per_line: Option<f64>,
    /// Most expensive PRs (or branches without a PR).
    pub features: Vec<Feature>,
    /// Latest commits, newest first (at most 200).
    pub recent: Vec<CommitRow>,
}

fn repo_name(root: &str) -> String {
    norm(root).rsplit('/').next().unwrap_or(root).to_string()
}

/// Commit costs and metrics for the sessions within the filters.
pub fn code_stats(conn: &Connection, f: &Filters, mode: CostMode) -> Result<CodeStats> {
    let w = Where::new(f, true, true);
    let col = mode.col();
    let (total_cost, sessions): (f64, i64) = conn.query_row(
        &format!(
            "SELECT COALESCE(sum({col}), 0), count(*) FROM session {}",
            w.sql
        ),
        rusqlite::params_from_iter(w.params.iter()),
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    // One row per link; commits, features and session counts are folded in memory.
    let sql = format!(
        "SELECT sc.repo_id, r.root, c.hash, c.ts, c.subject, c.added, c.deleted, c.pr, c.branch,
            sc.confidence = 'high', s.{col} * sc.weight, s.source, s.session_id
         FROM session_commit sc
         JOIN session s ON s.source = sc.source AND s.session_id = sc.session_id
         JOIN git_commit c ON c.repo_id = sc.repo_id AND c.hash = sc.hash
         JOIN git_repo r ON r.id = sc.repo_id
         WHERE s.rowid IN (SELECT rowid FROM session {})",
        w.sql
    );
    let mut commits: HashMap<(i64, String), (CommitRow, i64)> = HashMap::new();
    let mut linked: HashSet<Key> = HashSet::new();
    let mut feature_sessions: HashMap<FeatureKey, HashSet<Key>> = HashMap::new();
    let mut roots: HashMap<i64, String> = HashMap::new();
    {
        let mut st = conn.prepare(&sql)?;
        let mut q = st.query(rusqlite::params_from_iter(w.params.iter()))?;
        while let Some(r) = q.next()? {
            let repo_id: i64 = r.get(0)?;
            let hash: String = r.get(2)?;
            let key: Key = (r.get(11)?, r.get(12)?);
            let pr: Option<i64> = r.get(7)?;
            let branch: Option<String> = r.get(8)?;
            let fkey = (
                repo_id,
                pr,
                if pr.is_some() { None } else { branch.clone() },
            );
            if fkey.1.is_some() || fkey.2.is_some() {
                feature_sessions
                    .entry(fkey)
                    .or_default()
                    .insert(key.clone());
            }
            linked.insert(key);
            let high: bool = r.get(9)?;
            let cost: f64 = r.get(10)?;
            let repo = roots
                .entry(repo_id)
                .or_insert_with(|| {
                    r.get::<_, String>(1)
                        .map(|x| repo_name(&x))
                        .unwrap_or_default()
                })
                .clone();
            let e = commits.entry((repo_id, hash.clone())).or_insert_with(|| {
                (
                    CommitRow {
                        repo,
                        hash,
                        ts: r.get(3).unwrap_or(0),
                        subject: r.get(4).unwrap_or(None),
                        added: r.get(5).unwrap_or(0),
                        deleted: r.get(6).unwrap_or(0),
                        pr,
                        branch,
                        confidence: "medium".into(),
                        cost: 0.0,
                        sessions: 0,
                        share: 1.0,
                    },
                    repo_id,
                )
            });
            e.0.cost += cost;
            e.0.sessions += 1;
            if high {
                e.0.confidence = "high".into();
            }
        }
    }
    let mut rows: Vec<(CommitRow, i64)> = commits.into_values().collect();
    rows.sort_by(|a, b| b.0.ts.cmp(&a.0.ts).then(a.0.hash.cmp(&b.0.hash)));
    let linked_sessions = linked.len() as i64;
    let mut features: HashMap<FeatureKey, (Feature, f64)> = HashMap::new();
    let (mut linked_cost, mut lines, mut pr_cost) = (0.0, 0i64, 0.0);
    let mut prs: HashSet<(i64, i64)> = HashSet::new();
    for (c, repo_id) in &rows {
        linked_cost += c.cost;
        lines += c.added + c.deleted;
        if let Some(pr) = c.pr {
            prs.insert((*repo_id, pr));
            pr_cost += c.cost;
        }
        let branch = if c.pr.is_some() {
            None
        } else {
            c.branch.clone()
        };
        if c.pr.is_none() && branch.is_none() {
            continue;
        }
        let key = (*repo_id, c.pr, branch.clone());
        let e = features.entry(key.clone()).or_insert_with(|| {
            (
                Feature {
                    repo: c.repo.clone(),
                    pr: c.pr,
                    branch,
                    title: None,
                    cost: 0.0,
                    commits: 0,
                    lines: 0,
                    sessions: feature_sessions.get(&key).map_or(0, |s| s.len() as i64),
                    first_ts: c.ts,
                    last_ts: c.ts,
                },
                -1.0,
            )
        });
        e.0.cost += c.cost;
        e.0.commits += 1;
        e.0.lines += c.added + c.deleted;
        e.0.first_ts = e.0.first_ts.min(c.ts);
        e.0.last_ts = e.0.last_ts.max(c.ts);
        if c.cost > e.1 {
            e.1 = c.cost;
            e.0.title = c.subject.clone();
        }
    }
    let mut features: Vec<Feature> = features.into_values().map(|(f, _)| f).collect();
    features.sort_by(|a, b| b.cost.total_cmp(&a.cost));
    features.truncate(10);
    let mut repos: Vec<RepoInfo> = {
        let mut st = conn.prepare(
            "SELECT r.root, r.user_email IS NOT NULL,
                (SELECT count(*) FROM git_commit c WHERE c.repo_id = r.id)
             FROM git_repo r ORDER BY r.root",
        )?;
        let rows = st
            .query_map([], |r| {
                let root: String = r.get(0)?;
                Ok(RepoInfo {
                    name: repo_name(&root),
                    root,
                    has_email: r.get(1)?,
                    commits: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    if !f.projects.is_empty() {
        let names: HashSet<String> = f.projects.iter().map(|p| p.to_lowercase()).collect();
        let used: HashSet<&str> = rows.iter().map(|(c, _)| c.repo.as_str()).collect();
        repos.retain(|r| names.contains(&r.name.to_lowercase()) || used.contains(r.name.as_str()));
    }
    let commits = rows.len() as i64;
    let prs_n = prs.len() as i64;
    let div = |a: f64, b: i64| (b > 0).then_some(a / b as f64);
    Ok(CodeStats {
        repos,
        commits,
        prs: prs_n,
        lines,
        linked_cost,
        total_cost,
        linked_sessions,
        sessions,
        cost_per_commit: div(linked_cost, commits),
        cost_per_pr: div(pr_cost, prs_n),
        cost_per_line: div(linked_cost, lines),
        features,
        recent: rows.into_iter().take(200).map(|(c, _)| c).collect(),
    })
}

/// Commits linked to one session, with the session's cost share of each.
pub fn session_commits(
    conn: &Connection,
    source: &str,
    session_id: &str,
    mode: CostMode,
) -> Result<Vec<CommitRow>> {
    let col = mode.col();
    let cost: Option<f64> = conn
        .query_row(
            &format!("SELECT {col} FROM session WHERE source = ?1 AND session_id = ?2"),
            params![source, session_id],
            |r| r.get(0),
        )
        .optional()?;
    let cost = cost.unwrap_or(0.0);
    let mut st = conn.prepare(
        "SELECT r.root, c.hash, c.ts, c.subject, c.added, c.deleted, c.pr, c.branch,
            sc.confidence, sc.weight, sc.share,
            (SELECT count(*) FROM session_commit o WHERE o.repo_id = sc.repo_id AND o.hash = sc.hash)
         FROM session_commit sc
         JOIN git_commit c ON c.repo_id = sc.repo_id AND c.hash = sc.hash
         JOIN git_repo r ON r.id = sc.repo_id
         WHERE sc.source = ?1 AND sc.session_id = ?2 ORDER BY c.ts",
    )?;
    let rows = st
        .query_map(params![source, session_id], |r| {
            Ok(CommitRow {
                repo: repo_name(&r.get::<_, String>(0)?),
                hash: r.get(1)?,
                ts: r.get(2)?,
                subject: r.get(3)?,
                added: r.get(4)?,
                deleted: r.get(5)?,
                pr: r.get(6)?,
                branch: r.get(7)?,
                confidence: r.get(8)?,
                cost: cost * r.get::<_, f64>(9)?,
                share: r.get(10)?,
                sessions: r.get(11)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests;
