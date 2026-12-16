//! Code and projects: the type of work of each session (8), cost by folder and file (10), and by
//! language and stack (11). Code survival (9) lives in `survival`. See docs/code-and-projects.md.
//!
//! Everything here is computed from what is already stored: commit branches and subjects of the
//! git link, and the file paths of reads and edits. Stack detection looks at which build files a
//! project folder holds (and the dependency names in them); nothing is stored.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use anyhow::{bail, Result};
use rusqlite::{params, params_from_iter, types::Value as SqlValue, Connection, Transaction};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::query::{bucket_range, bucket_start, Calendar, CostMode, Filters, Granularity, Where};

/// Work types, in display order. `other` covers sessions with no signal or none that matched.
pub const KINDS: [&str; 6] = ["feature", "bug", "refactor", "tests", "docs", "other"];
/// Tools whose logs hold the file paths of reads and edits.
pub const WITH_FILES: [&str; 2] = ["claude_code", "codex"];

// --------------------------------------------------------------------------- classification

fn kind_of_word(w: &str) -> Option<&'static str> {
    Some(match w {
        "fix" | "fixes" | "fixed" | "fixing" | "bug" | "bugfix" | "bugfixes" | "hotfix"
        | "patch" | "resolve" | "resolves" | "resolved" | "correct" | "repair" | "revert" => "bug",
        "feat" | "feature" | "features" | "add" | "adds" | "added" | "implement" | "implements"
        | "implemented" | "introduce" | "introduces" | "support" | "allow" | "enable" | "new"
        | "create" | "show" => "feature",
        "refactor" | "refactors" | "refactored" | "refactoring" | "rename" | "renames" | "move"
        | "moves" | "extract" | "simplify" | "simplifies" | "cleanup" | "clean" | "tidy"
        | "restructure" | "reorganize" | "reorganise" | "split" | "perf" | "optimize"
        | "optimise" | "speed" | "style" => "refactor",
        "docs" | "doc" | "documentation" | "document" | "documents" | "readme" | "changelog" => {
            "docs"
        }
        "test" | "tests" | "testing" | "spec" | "specs" => "tests",
        "chore" | "ci" | "build" | "deps" | "release" | "bump" | "merge" => "other",
        _ => return None,
    })
}

/// Work type from a branch name: its first part (`fix/…`, `feature-…`, `docs_…`).
/// `main`, `master`, `develop` and unprefixed names say nothing.
pub fn kind_from_branch(branch: &str) -> Option<&'static str> {
    let b = branch.trim().to_lowercase();
    let b = b.strip_prefix("refs/heads/").unwrap_or(&b);
    let head = b.split(['/', '-', '_', '.']).next().unwrap_or("");
    if !b.contains(['/', '-', '_']) {
        return None;
    }
    kind_of_word(head)
}

/// Work type from a commit subject: a conventional-commit type (`fix(api)!: …`) or the first
/// word (`Fix …`, `Add …`, `Refactor …`). "Update README" and the like count as docs.
pub fn kind_from_subject(subject: &str) -> Option<&'static str> {
    let s = subject.trim().to_lowercase();
    if let Some((head, _)) = s.split_once(':') {
        let t = head.split(['(', '!']).next().unwrap_or("").trim();
        if !t.contains(' ') && !t.is_empty() {
            if let Some(k) = kind_of_word(t) {
                return Some(k);
            }
        }
    }
    let mut words = s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    let first = words.next()?;
    if let Some(k) = kind_of_word(first) {
        return Some(k);
    }
    if matches!(
        first,
        "update" | "improve" | "improves" | "tweak" | "polish"
    ) {
        let rest: Vec<&str> = words.collect();
        if rest
            .iter()
            .any(|w| matches!(*w, "readme" | "docs" | "documentation" | "changelog"))
        {
            return Some("docs");
        }
        if rest.iter().any(|w| matches!(*w, "test" | "tests")) {
            return Some("tests");
        }
    }
    None
}

/// What a file is: `docs`, `tests` or ordinary code.
pub fn file_class(path: &str) -> &'static str {
    let p = path.replace('\\', "/").to_lowercase();
    let name = p.rsplit('/').next().unwrap_or(&p);
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let dirs: Vec<&str> = p.split('/').collect();
    let in_dir = |d: &[&str]| {
        dirs[..dirs.len().saturating_sub(1)]
            .iter()
            .any(|x| d.contains(x))
    };
    if in_dir(&[
        "test",
        "tests",
        "__tests__",
        "spec",
        "specs",
        "e2e",
        "testdata",
        "fixtures",
    ]) || name.contains(".test.")
        || name.contains(".spec.")
        || name.contains("_test.")
        || name.contains("_spec.")
        || (name.starts_with("test_") && ext == "py")
        || name.ends_with("test.java")
        || name.ends_with("tests.cs")
    {
        return "tests";
    }
    if matches!(ext, "md" | "mdx" | "rst" | "adoc" | "txt")
        || in_dir(&["docs", "doc", "documentation"])
    {
        return "docs";
    }
    "code"
}

/// Work type from the files a session edited: docs or tests when they are at least 70% of the
/// edited files. Edits alone cannot tell a bug fix from a feature.
pub fn kind_from_files<'a>(paths: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
    let (mut n, mut docs, mut tests) = (0usize, 0usize, 0usize);
    for p in paths {
        n += 1;
        match file_class(p) {
            "docs" => docs += 1,
            "tests" => tests += 1,
            _ => {}
        }
    }
    if n == 0 {
        return None;
    }
    if docs * 10 >= n * 7 {
        Some("docs")
    } else if tests * 10 >= n * 7 {
        Some("tests")
    } else {
        None
    }
}

/// The most frequent kind; ties go to the first in [`KINDS`].
fn majority(kinds: &[&'static str]) -> Option<&'static str> {
    let mut best: Option<(&'static str, usize)> = None;
    for k in KINDS {
        let n = kinds.iter().filter(|x| **x == k).count();
        if n > 0 && best.is_none_or(|(_, b)| n > b) {
            best = Some((k, n));
        }
    }
    best.map(|(k, _)| k)
}

/// What a session's type was decided from.
#[derive(Debug, Clone, Default)]
pub struct Signals {
    pub branches: Vec<String>,
    pub subjects: Vec<String>,
    pub files: Vec<String>,
}

/// The automatic work type and what decided it: `branch`, `commits`, `files`, `unmatched`
/// (signals that fit no type) or `none` (no git link and no edited files).
pub fn classify(s: &Signals) -> (&'static str, &'static str) {
    let b: Vec<_> = s
        .branches
        .iter()
        .filter_map(|x| kind_from_branch(x))
        .collect();
    if let Some(k) = majority(&b) {
        return (k, "branch");
    }
    let c: Vec<_> = s
        .subjects
        .iter()
        .filter_map(|x| kind_from_subject(x))
        .collect();
    if let Some(k) = majority(&c) {
        return (k, "commits");
    }
    if let Some(k) = kind_from_files(s.files.iter().map(String::as_str)) {
        return (k, "files");
    }
    if s.branches.is_empty() && s.subjects.is_empty() && s.files.is_empty() {
        ("other", "none")
    } else {
        ("other", "unmatched")
    }
}

type Key = (String, String);

/// Signals of the given sessions (all sessions when `only` is `None`), edits from `since` on.
fn signals(conn: &Connection, only: Option<&Key>, since: i64) -> Result<HashMap<Key, Signals>> {
    let mut out: HashMap<Key, Signals> = HashMap::new();
    let (cond, ps): (&str, Vec<SqlValue>) = match only {
        Some((s, id)) => (
            " AND sc.source = ? AND sc.session_id = ?",
            vec![SqlValue::Text(s.clone()), SqlValue::Text(id.clone())],
        ),
        None => ("", Vec::new()),
    };
    let mut st = conn.prepare(&format!(
        "SELECT sc.source, sc.session_id, c.branch, c.subject FROM session_commit sc
         JOIN git_commit c ON c.repo_id = sc.repo_id AND c.hash = sc.hash WHERE 1 = 1{cond}"
    ))?;
    let mut q = st.query(params_from_iter(ps.iter()))?;
    while let Some(r) = q.next()? {
        let e = out.entry((r.get(0)?, r.get(1)?)).or_default();
        if let Some(b) = r.get::<_, Option<String>>(2)? {
            e.branches.push(b);
        }
        if let Some(s) = r.get::<_, Option<String>>(3)? {
            e.subjects.push(s);
        }
    }
    let cond = cond.replace("sc.", "");
    let mut st = conn.prepare(&format!(
        "SELECT DISTINCT source, session_id, file_path FROM tool_call
         WHERE kind = 'edit' AND file_path IS NOT NULL AND ts >= ?{cond}"
    ))?;
    let mut all = vec![SqlValue::Integer(since)];
    all.extend(ps);
    let mut q = st.query(params_from_iter(all.iter()))?;
    while let Some(r) = q.next()? {
        let e = out.entry((r.get(0)?, r.get(1)?)).or_default();
        e.files.push(r.get(2)?);
    }
    Ok(out)
}

fn manual(conn: &Connection) -> Result<HashMap<Key, String>> {
    let mut st = conn.prepare("SELECT source, session_id, kind FROM session_work")?;
    let rows = st
        .query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkKindRow {
    pub kind: String,
    pub sessions: i64,
    pub tokens: i64,
    pub cost: f64,
    /// Sessions whose type was set by hand.
    pub manual: i64,
    /// Cost per bucket, aligned with `WorkKinds::buckets`.
    pub series: Vec<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkKinds {
    pub buckets: Vec<i64>,
    /// Every kind in [`KINDS`] order, also those with no sessions.
    pub rows: Vec<WorkKindRow>,
    /// Sessions by what decided their type: manual, branch, commits, files, unmatched, none.
    pub signals: Vec<(String, i64)>,
}

/// Cost, tokens and sessions by work type (by session start day).
pub fn work_kinds(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    g: Granularity,
    cal: Calendar,
) -> Result<WorkKinds> {
    let w = Where::new(f, true, true);
    let col = mode.col();
    let mut st = conn.prepare(&format!(
        "SELECT source, session_id, start_day, total_tokens, {col}, start_ts FROM session {}",
        w.sql
    ))?;
    let mut sessions: Vec<(Key, i64, i64, f64)> = Vec::new();
    let mut since = i64::MAX;
    let mut q = st.query(params_from_iter(w.params.iter()))?;
    while let Some(r) = q.next()? {
        sessions.push(((r.get(0)?, r.get(1)?), r.get(2)?, r.get(3)?, r.get(4)?));
        since = since.min(r.get(5)?);
    }
    let sig = if sessions.is_empty() {
        HashMap::new()
    } else {
        signals(conn, None, since)?
    };
    let man = manual(conn)?;
    let mut rows: BTreeMap<&str, (WorkKindRow, BTreeMap<i64, f64>)> = BTreeMap::new();
    let mut by_signal: BTreeMap<&str, i64> = BTreeMap::new();
    let (mut lo, mut hi) = (i64::MAX, i64::MIN);
    let empty = Signals::default();
    for (key, day, tokens, cost) in &sessions {
        let (kind, signal) = match man.get(key) {
            Some(k) => (
                KINDS.iter().copied().find(|x| x == k).unwrap_or("other"),
                "manual",
            ),
            None => classify(sig.get(key).unwrap_or(&empty)),
        };
        *by_signal.entry(signal).or_default() += 1;
        lo = lo.min(*day);
        hi = hi.max(*day);
        let e = rows.entry(kind).or_default();
        e.0.sessions += 1;
        e.0.tokens += tokens;
        e.0.cost += cost;
        e.0.manual += (signal == "manual") as i64;
        *e.1.entry(bucket_start(*day, g, cal.week_starts_monday))
            .or_default() += cost;
    }
    let from = f
        .from_day
        .unwrap_or(if lo == i64::MAX { cal.today } else { lo });
    let to = f
        .to_day
        .unwrap_or(if hi == i64::MIN { cal.today } else { hi });
    let buckets = bucket_range(from, to, g, cal.week_starts_monday);
    let rows = KINDS
        .iter()
        .map(|k| {
            let (mut r, by) = rows.remove(k).unwrap_or_default();
            r.kind = k.to_string();
            r.series = buckets
                .iter()
                .map(|b| by.get(b).copied().unwrap_or(0.0))
                .collect();
            r
        })
        .collect();
    let signals = ["manual", "branch", "commits", "files", "unmatched", "none"]
        .iter()
        .map(|s| (s.to_string(), by_signal.get(s).copied().unwrap_or(0)))
        .collect();
    Ok(WorkKinds {
        buckets,
        rows,
        signals,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionWork {
    /// The type in effect: the manual one if set, else the automatic one.
    pub kind: String,
    /// What the signals say.
    pub auto_kind: String,
    /// What decided the automatic type (see [`classify`]).
    pub signal: String,
    pub manual: bool,
}

pub fn session_work(conn: &Connection, source: &str, session_id: &str) -> Result<SessionWork> {
    let key: Key = (source.to_string(), session_id.to_string());
    let sig = signals(conn, Some(&key), 0)?;
    let (auto_kind, signal) = classify(sig.get(&key).unwrap_or(&Signals::default()));
    let set: Option<String> = conn
        .query_row(
            "SELECT kind FROM session_work WHERE source = ?1 AND session_id = ?2",
            params![source, session_id],
            |r| r.get(0),
        )
        .ok();
    Ok(SessionWork {
        kind: set.clone().unwrap_or_else(|| auto_kind.to_string()),
        auto_kind: auto_kind.to_string(),
        signal: signal.to_string(),
        manual: set.is_some(),
    })
}

/// Set a session's type by hand; `None` goes back to the automatic one.
pub fn set_session_work(
    tx: &Transaction,
    source: &str,
    session_id: &str,
    kind: Option<&str>,
) -> Result<()> {
    match kind {
        Some(k) => {
            if !KINDS.contains(&k) {
                bail!("unknown work type: {k}");
            }
            tx.execute(
                "INSERT INTO session_work(source, session_id, kind) VALUES(?1, ?2, ?3)
                 ON CONFLICT(source, session_id) DO UPDATE SET kind = excluded.kind",
                params![source, session_id, k],
            )?;
        }
        None => {
            tx.execute(
                "DELETE FROM session_work WHERE source = ?1 AND session_id = ?2",
                params![source, session_id],
            )?;
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ file reads and edits

/// Cost expression of one request.
fn event_cost(mode: CostMode) -> &'static str {
    match mode {
        CostMode::Api => "COALESCE(cost_api, 0)",
        CostMode::Reported => "COALESCE(cost_reported, 0)",
        CostMode::Best => "COALESCE(cost_reported, cost_api, 0)",
    }
}

/// One file touched by a request: (request key, request cost, project path, project name,
/// file path, kind) — kind is `read` or `edit`.
struct Touch {
    event: String,
    cost: f64,
    root: Option<String>,
    project: String,
    path: String,
    edit: bool,
    session: Key,
}

/// Reads and edits with a file path in the filter, with the cost of the request behind them.
fn touches(conn: &Connection, f: &Filters, mode: CostMode, edits_only: bool) -> Result<Vec<Touch>> {
    let w = Where::new(f, false, true);
    let mut cond = w.sql.clone();
    let ps = w.params.clone();
    if !f.tags.is_empty() {
        cond = format!(
            "{} EXISTS (SELECT 1 FROM session_tag st WHERE st.source = usage_event.source \
             AND st.session_id = usage_event.session_id AND st.tag_id IN ({}))",
            if cond.is_empty() {
                "WHERE".into()
            } else {
                format!("{cond} AND")
            },
            crate::query::tag_list(&f.tags)
        );
    }
    let kinds = if edits_only {
        "('edit')"
    } else {
        "('read', 'edit')"
    };
    let sql = format!(
        "SELECT e.dedup_key, e.cost, e.project_path, COALESCE(e.project_name, ''), c.file_path,
                c.kind, c.source, COALESCE(c.session_id, '')
         FROM (SELECT dedup_key, {cost} AS cost, project_path, project_name FROM usage_event {cond}) e
         JOIN tool_call c ON c.event_key = e.dedup_key
         WHERE c.file_path IS NOT NULL AND c.file_path != '' AND c.kind IN {kinds}",
        cost = event_cost(mode),
    );
    let mut st = conn.prepare(&sql)?;
    let mut q = st.query(params_from_iter(ps.iter()))?;
    let mut out = Vec::new();
    while let Some(r) = q.next()? {
        out.push(Touch {
            event: r.get(0)?,
            cost: r.get(1)?,
            root: r.get(2)?,
            project: r.get(3)?,
            path: r.get(4)?,
            edit: r.get::<_, String>(5)? == "edit",
            session: (r.get(6)?, r.get(7)?),
        });
    }
    Ok(out)
}

/// Share of each request's cost per touch: a request's cost is split evenly over the distinct
/// files it read or edited.
fn shares(t: &[Touch]) -> Vec<f64> {
    let mut files: HashMap<&str, HashSet<&str>> = HashMap::new();
    for x in t {
        files.entry(&x.event).or_default().insert(&x.path);
    }
    // Each distinct (event, file) gets cost / n once; repeated touches of the same file share it.
    let mut seen: HashMap<(&str, &str), usize> = HashMap::new();
    for x in t {
        *seen.entry((&x.event, &x.path)).or_default() += 1;
    }
    t.iter()
        .map(|x| {
            let n = files[x.event.as_str()].len().max(1) as f64;
            let k = seen[&(x.event.as_str(), x.path.as_str())] as f64;
            x.cost / n / k
        })
        .collect()
}

/// Tools in the filter whose logs have no file paths.
fn silent_tools(conn: &Connection, f: &Filters) -> Result<Vec<String>> {
    let w = Where::new(f, true, true);
    let mut st = conn.prepare(&format!(
        "SELECT DISTINCT source FROM session {} ORDER BY source",
        w.sql
    ))?;
    let rows: Vec<String> = st
        .query_map(params_from_iter(w.params.iter()), |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .filter(|s| !WITH_FILES.contains(&s.as_str()))
        .collect())
}

fn norm(p: &str) -> String {
    let p = p.replace('\\', "/");
    p.trim_end_matches('/').to_string()
}

/// The path inside the project root, or `None` when the file is outside it.
pub fn relative<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    let root = root.trim_end_matches(['/', '\\']);
    if root.is_empty() || path.len() <= root.len() {
        return None;
    }
    let (head, rest) = path.split_at(root.len());
    let same = if cfg!(windows) {
        head.replace('\\', "/")
            .eq_ignore_ascii_case(&root.replace('\\', "/"))
    } else {
        head == root
    };
    (same && rest.starts_with(['/', '\\'])).then(|| &rest[1..])
}

// ------------------------------------------------------------------------------- folders

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FolderNode {
    /// Project name, folder name, file name, or for files outside the project the folder's
    /// full path.
    pub name: String,
    pub cost: f64,
    pub reads: i64,
    pub edits: i64,
    /// `true` for the node that sums the smaller children.
    #[serde(default)]
    pub rest: bool,
    /// `true` for the node of files outside the project folder.
    #[serde(default)]
    pub outside: bool,
    pub children: Vec<FolderNode>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Folders {
    /// One node per project, most expensive first.
    pub projects: Vec<FolderNode>,
    /// Cost of all reads and edits with a path (the tree's total).
    pub cost: f64,
    pub silent: Vec<String>,
}

/// Children kept per node; the rest are summed into one node.
const MAX_CHILDREN: usize = 12;
const MAX_PROJECTS: usize = 12;
/// Folder levels below the project (files sit below the last level).
const MAX_DEPTH: usize = 4;

#[derive(Default)]
struct Acc {
    cost: f64,
    reads: i64,
    edits: i64,
    kids: BTreeMap<String, Acc>,
    file: bool,
    outside: bool,
}

impl Acc {
    fn add(&mut self, cost: f64, edit: bool) {
        self.cost += cost;
        if edit {
            self.edits += 1;
        } else {
            self.reads += 1;
        }
    }
    fn node(self, name: String) -> FolderNode {
        let mut kids: Vec<FolderNode> = self.kids.into_iter().map(|(n, a)| a.node(n)).collect();
        kids.sort_by(|a, b| b.cost.total_cmp(&a.cost).then(a.name.cmp(&b.name)));
        if kids.len() > MAX_CHILDREN {
            let rest = kids.split_off(MAX_CHILDREN - 1);
            kids.push(FolderNode {
                name: String::new(),
                cost: rest.iter().map(|k| k.cost).sum(),
                reads: rest.iter().map(|k| k.reads).sum(),
                edits: rest.iter().map(|k| k.edits).sum(),
                rest: true,
                ..Default::default()
            });
        }
        FolderNode {
            name,
            cost: self.cost,
            reads: self.reads,
            edits: self.edits,
            rest: false,
            outside: self.outside,
            children: if self.file { Vec::new() } else { kids },
        }
    }
}

/// Cost of reads and edits as a tree: project → folders (up to four levels) → files. Files
/// outside the project folder sit under one "outside" node, by their folder.
pub fn folders(conn: &Connection, f: &Filters, mode: CostMode) -> Result<Folders> {
    let t = touches(conn, f, mode, false)?;
    let cost = shares(&t);
    let mut projects: BTreeMap<String, Acc> = BTreeMap::new();
    let mut total = 0.0;
    for (x, c) in t.iter().zip(cost) {
        total += c;
        let p = projects.entry(x.project.clone()).or_default();
        p.add(c, x.edit);
        let path = norm(&x.path);
        let absolute = path.starts_with('/') || path.as_bytes().get(1) == Some(&b':');
        let inside = if absolute {
            x.root.as_deref().and_then(|r| relative(&path, &norm(r)))
        } else {
            // Relative paths (Codex patches) are inside the project.
            Some(path.trim_start_matches("./"))
        };
        let leaf: &mut Acc = match inside {
            Some(rel) => {
                let parts: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
                let mut node = &mut *p;
                let (dirs, file) = parts.split_at(parts.len().saturating_sub(1));
                for d in dirs.iter().take(MAX_DEPTH) {
                    node = node.kids.entry(d.to_string()).or_default();
                    node.add(c, x.edit);
                }
                if dirs.len() > MAX_DEPTH {
                    // Deeper folders fold into the file name: "a/b/file.rs".
                    let tail = format!("{}/{}", dirs[MAX_DEPTH..].join("/"), file.join(""));
                    node = node.kids.entry(tail).or_default();
                } else {
                    node = node.kids.entry(file.join("")).or_default();
                }
                node
            }
            None => {
                let out = p.kids.entry(String::new()).or_default();
                out.outside = true;
                out.add(c, x.edit);
                let (dir, file) = path.rsplit_once('/').unwrap_or(("", &path));
                let d = out.kids.entry(dir.to_string()).or_default();
                d.add(c, x.edit);
                d.kids.entry(file.to_string()).or_default()
            }
        };
        leaf.file = true;
        leaf.add(c, x.edit);
    }
    let mut list: Vec<FolderNode> = projects.into_iter().map(|(n, a)| a.node(n)).collect();
    list.sort_by(|a, b| b.cost.total_cmp(&a.cost).then(a.name.cmp(&b.name)));
    list.truncate(MAX_PROJECTS);
    Ok(Folders {
        projects: list,
        cost: total,
        silent: silent_tools(conn, f)?,
    })
}

// ----------------------------------------------------------------------------- languages

/// Programming language of a file by its extension (or name); `None` for data and unknown
/// files.
pub fn language_of(path: &str) -> Option<&'static str> {
    let name = path.replace('\\', "/");
    let name = name.rsplit('/').next().unwrap_or("").to_lowercase();
    if name == "dockerfile" || name.starts_with("dockerfile.") {
        return Some("Dockerfile");
    }
    if name == "makefile" {
        return Some("Makefile");
    }
    let ext = name.rsplit_once('.')?.1;
    Some(match ext {
        "rs" => "Rust",
        "ts" | "mts" | "cts" => "TypeScript",
        "tsx" => "TypeScript (JSX)",
        "js" | "mjs" | "cjs" => "JavaScript",
        "jsx" => "JavaScript (JSX)",
        "py" | "pyi" => "Python",
        "go" => "Go",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "swift" => "Swift",
        "c" | "h" => "C",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => "C++",
        "cs" => "C#",
        "rb" => "Ruby",
        "php" => "PHP",
        "scala" => "Scala",
        "dart" => "Dart",
        "ex" | "exs" => "Elixir",
        "erl" | "hrl" => "Erlang",
        "hs" => "Haskell",
        "lua" => "Lua",
        "r" => "R",
        "jl" => "Julia",
        "zig" => "Zig",
        "sh" | "bash" | "zsh" => "Shell",
        "ps1" | "psm1" => "PowerShell",
        "sql" => "SQL",
        "html" | "htm" => "HTML",
        "css" | "scss" | "sass" | "less" => "CSS",
        "vue" => "Vue",
        "svelte" => "Svelte",
        "md" | "mdx" | "rst" | "adoc" => "Markdown",
        "json" | "yaml" | "yml" | "toml" | "xml" | "ini" => "config",
        "proto" => "Protobuf",
        "tf" | "hcl" => "Terraform",
        "wit" | "wat" => "WebAssembly",
        "ipynb" => "Jupyter",
        _ => return None,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LanguageRow {
    pub language: String,
    /// Share of the cost of requests that edited files of this language.
    pub cost: f64,
    pub edits: i64,
    pub files: i64,
    pub sessions: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProjectStack {
    pub project: String,
    /// Recognised stack, most specific first ("React", "TypeScript", "Node.js", "Rust", …).
    pub stack: Vec<String>,
    pub cost: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Languages {
    pub rows: Vec<LanguageRow>,
    /// Stacks of the projects in the filter whose folders exist on this computer.
    pub projects: Vec<ProjectStack>,
    /// Cost per stack item over those projects (a project counts under each of its items).
    pub stacks: Vec<(String, f64)>,
    pub silent: Vec<String>,
}

/// Cost by language of the edited files, and the stack of each project.
pub fn languages(conn: &Connection, f: &Filters, mode: CostMode) -> Result<Languages> {
    languages_with(conn, f, mode, detect_stack)
}

/// [`languages`] with another stack detector (the demo's projects have no folders).
pub fn languages_with(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    detect: impl Fn(&Path) -> Vec<String>,
) -> Result<Languages> {
    let t = touches(conn, f, mode, true)?;
    let cost = shares(&t);
    #[derive(Default)]
    struct L {
        cost: f64,
        edits: i64,
        files: HashSet<String>,
        sessions: HashSet<Key>,
    }
    let mut by: HashMap<&'static str, L> = HashMap::new();
    for (x, c) in t.iter().zip(cost) {
        let lang = language_of(&x.path).unwrap_or("other");
        let e = by.entry(lang).or_default();
        e.cost += c;
        e.edits += 1;
        e.files.insert(x.path.clone());
        e.sessions.insert(x.session.clone());
    }
    let mut rows: Vec<LanguageRow> = by
        .into_iter()
        .map(|(k, l)| LanguageRow {
            language: k.to_string(),
            cost: l.cost,
            edits: l.edits,
            files: l.files.len() as i64,
            sessions: l.sessions.len() as i64,
        })
        .collect();
    rows.sort_by(|a, b| b.cost.total_cmp(&a.cost).then(b.edits.cmp(&a.edits)));

    // Stacks: project folders on this computer, by project name.
    let w = Where::new(f, true, true);
    let col = mode.col();
    let mut st = conn.prepare(&format!(
        "SELECT COALESCE(project_name, ''), project_path, sum({col}) FROM session {}
         GROUP BY project_name, project_path",
        w.clone_with("machine = '' AND project_path IS NOT NULL", [])
            .sql
    ))?;
    let mut projects: BTreeMap<String, (Vec<String>, f64)> = BTreeMap::new();
    let mut q = st.query(params_from_iter(w.params.iter()))?;
    while let Some(r) = q.next()? {
        let e = projects.entry(r.get(0)?).or_default();
        e.0.push(r.get(1)?);
        e.1 += r.get::<_, f64>(2)?;
    }
    let mut out_projects = Vec::new();
    let mut stacks: HashMap<String, f64> = HashMap::new();
    for (project, (paths, cost)) in projects {
        let mut stack: Vec<String> = Vec::new();
        for p in paths.iter().take(4) {
            for s in detect(Path::new(p)) {
                if !stack.contains(&s) {
                    stack.push(s);
                }
            }
        }
        if stack.is_empty() {
            continue;
        }
        for s in &stack {
            *stacks.entry(s.clone()).or_default() += cost;
        }
        out_projects.push(ProjectStack {
            project,
            stack,
            cost,
        });
    }
    out_projects.sort_by(|a, b| b.cost.total_cmp(&a.cost));
    let mut stacks: Vec<(String, f64)> = stacks.into_iter().collect();
    stacks.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(Languages {
        rows,
        projects: out_projects,
        stacks,
        silent: silent_tools(conn, f)?,
    })
}

/// Dependency names that name a framework, by the manifest they appear in.
const NPM: [(&str, &str); 14] = [
    ("next", "Next.js"),
    ("react", "React"),
    ("vue", "Vue"),
    ("svelte", "Svelte"),
    ("@angular/core", "Angular"),
    ("solid-js", "Solid"),
    ("@tauri-apps/api", "Tauri"),
    ("electron", "Electron"),
    ("express", "Express"),
    ("fastify", "Fastify"),
    ("@nestjs/core", "NestJS"),
    ("vite", "Vite"),
    ("tailwindcss", "Tailwind CSS"),
    ("typescript", "TypeScript"),
];
const PY: [(&str, &str); 6] = [
    ("django", "Django"),
    ("flask", "Flask"),
    ("fastapi", "FastAPI"),
    ("torch", "PyTorch"),
    ("pandas", "pandas"),
    ("numpy", "NumPy"),
];
const RUST: [(&str, &str); 4] = [
    ("tauri", "Tauri"),
    ("tokio", "Tokio"),
    ("axum", "Axum"),
    ("actix-web", "Actix"),
];

/// Largest manifest read, in bytes.
const MAX_MANIFEST: u64 = 512 * 1024;

fn read_small(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    if !m.is_file() || m.len() > MAX_MANIFEST {
        return None;
    }
    std::fs::read_to_string(p).ok()
}

fn package_deps(text: &str) -> HashSet<String> {
    let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let mut out = HashSet::new();
    for k in ["dependencies", "devDependencies", "peerDependencies"] {
        if let Some(o) = v.get(k).and_then(|x| x.as_object()) {
            out.extend(o.keys().cloned());
        }
    }
    out
}

/// Words that look like dependency names in a TOML or requirements file.
fn dep_words(text: &str) -> HashSet<String> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .flat_map(|l| {
            l.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
                .map(|w| w.to_lowercase())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// What one folder's build files say.
fn stack_of_dir(dir: &Path, out: &mut Vec<String>) {
    let push = |out: &mut Vec<String>, s: &str| {
        if !out.iter().any(|x| x == s) {
            out.push(s.to_string());
        }
    };
    let has = |n: &str| dir.join(n).exists();
    if let Some(t) = read_small(&dir.join("package.json")) {
        let deps = package_deps(&t);
        for (d, name) in NPM {
            if deps.contains(d) {
                push(out, name);
            }
        }
        if has("tsconfig.json") {
            push(out, "TypeScript");
        }
        push(out, "Node.js");
    }
    if let Some(t) = read_small(&dir.join("Cargo.toml")) {
        let words = dep_words(&t);
        for (d, name) in RUST {
            if words.contains(d) {
                push(out, name);
            }
        }
        push(out, "Rust");
    }
    let py: Vec<String> = ["pyproject.toml", "requirements.txt", "setup.py", "Pipfile"]
        .iter()
        .filter_map(|n| read_small(&dir.join(n)))
        .collect();
    if !py.is_empty() {
        let words: HashSet<String> = py.iter().flat_map(|t| dep_words(t)).collect();
        for (d, name) in PY {
            if words.contains(d) {
                push(out, name);
            }
        }
        push(out, "Python");
    }
    if has("go.mod") {
        push(out, "Go");
    }
    if has("pom.xml") {
        push(out, "Java (Maven)");
    }
    if has("build.gradle.kts") || has("settings.gradle.kts") {
        push(out, "Kotlin (Gradle)");
    } else if has("build.gradle") {
        push(out, "Java (Gradle)");
    }
    if let Some(t) = read_small(&dir.join("Gemfile")) {
        if t.contains("rails") {
            push(out, "Rails");
        }
        push(out, "Ruby");
    }
    if let Some(t) = read_small(&dir.join("composer.json")) {
        if t.contains("laravel/framework") {
            push(out, "Laravel");
        }
        push(out, "PHP");
    }
    if has("Package.swift") {
        push(out, "Swift");
    }
    if let Some(t) = read_small(&dir.join("pubspec.yaml")) {
        if t.contains("flutter") {
            push(out, "Flutter");
        }
        push(out, "Dart");
    }
    if has("mix.exs") {
        push(out, "Elixir");
    }
    if has("CMakeLists.txt") {
        push(out, "C/C++ (CMake)");
    }
    if has("tauri.conf.json") {
        push(out, "Tauri");
    }
    if has("Dockerfile") || has("docker-compose.yml") || has("compose.yaml") {
        push(out, "Docker");
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten().take(400) {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.ends_with(".csproj") || n.ends_with(".sln") || n.ends_with(".fsproj") {
                push(out, ".NET");
                break;
            }
        }
    }
}

/// The stack of a project folder from its build files and those of its direct subfolders
/// (monorepos: `ui/`, `backend/`, `src-tauri/`). Only file names and dependency names are
/// looked at; nothing is kept. Frameworks come before languages and runtimes.
pub fn detect_stack(dir: &Path) -> Vec<String> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut out = Vec::new();
    stack_of_dir(dir, &mut out);
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut subs: Vec<_> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .filter(|p| {
                let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase());
                !n.as_deref().is_some_and(|n| {
                    n.starts_with('.')
                        || matches!(
                            n,
                            "node_modules" | "target" | "dist" | "build" | "vendor" | "venv"
                        )
                })
            })
            .collect();
        subs.sort();
        for s in subs.iter().take(30) {
            stack_of_dir(s, &mut out);
        }
    }
    // Frameworks first, then languages and runtimes, then tools.
    let rank = |s: &str| match s {
        "Node.js" | "Rust" | "Python" | "Go" | "TypeScript" | "Ruby" | "PHP" | "Dart" | "Swift"
        | "Elixir" | ".NET" => 1,
        "Docker" | "Vite" | "Tailwind CSS" | "C/C++ (CMake)" => 2,
        _ => 0,
    };
    out.sort_by_key(|s| rank(s));
    out
}

#[cfg(test)]
mod tests;
