//! Code survival (9): how many of the lines added in commits linked to AI sessions are still in
//! the repository 7, 30 and 90 days later. See docs/code-and-projects.md.
//!
//! For a commit C and a horizon of N days, the repository is looked at as it was N days after C:
//! the last commit on the first-parent line of HEAD at that time. `git blame` of the files C
//! added lines to, at that commit, says how many lines are still attributed to C. Measured in the
//! background after the git link syncs, a few seconds at a time, and stored: a measurement never
//! changes once made. Only counts are kept, never file content.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;
use rusqlite::{params, params_from_iter, Connection, Transaction};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::git;
use crate::query::{Filters, Where};

const DAY: i64 = 86_400_000;
/// Days after a commit at which its lines are counted.
pub const HORIZONS: [i64; 3] = [7, 30, 90];
/// Files of one commit blamed at most (the largest by added lines).
const MAX_FILES: usize = 40;

/// One measurement to make.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub repo_id: i64,
    pub root: String,
    pub hash: String,
    pub ts: i64,
    pub horizon: i64,
}

/// What was found: `alive` is `None` when the commit was not on the main line by then.
#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    pub repo_id: i64,
    pub hash: String,
    pub horizon: i64,
    pub added: i64,
    pub alive: Option<i64>,
}

/// Commits linked to sessions that are old enough for a horizon and not measured for it yet,
/// oldest first.
pub fn pending(conn: &Connection, now: i64, limit: usize) -> Result<Vec<Job>> {
    let mut out = Vec::new();
    let mut st = conn.prepare(
        "SELECT DISTINCT c.repo_id, r.root, c.hash, c.ts FROM session_commit sc
         JOIN git_commit c ON c.repo_id = sc.repo_id AND c.hash = sc.hash
         JOIN git_repo r ON r.id = c.repo_id
         WHERE c.ts <= ?1 AND NOT EXISTS (SELECT 1 FROM code_survival s
             WHERE s.repo_id = c.repo_id AND s.hash = c.hash AND s.horizon = ?2)
         ORDER BY c.ts, c.hash LIMIT ?3",
    )?;
    for h in HORIZONS {
        let mut q = st.query(params![now - h * DAY, h, limit as i64])?;
        while let Some(r) = q.next()? {
            out.push(Job {
                repo_id: r.get(0)?,
                root: r.get(1)?,
                hash: r.get(2)?,
                ts: r.get(3)?,
                horizon: h,
            });
        }
    }
    out.sort_by(|a, b| (a.horizon, a.ts, &a.hash).cmp(&(b.horizon, b.ts, &b.hash)));
    out.truncate(limit);
    Ok(out)
}

/// Hashes are compared by their first 39 characters: git prints a boundary commit as `^` and
/// one character less.
const KEY: usize = 39;

fn key(hash: &str) -> &str {
    &hash[..hash.len().min(KEY)]
}

/// Lines per commit (by [`key`]) in `git blame -l -s` output.
pub fn count_blame(out: &str) -> HashMap<String, i64> {
    let mut m: HashMap<String, i64> = HashMap::new();
    for line in out.lines() {
        let h = line.split(' ').next().unwrap_or("").trim_start_matches('^');
        if h.len() >= KEY && h.bytes().all(|b| b.is_ascii_hexdigit()) {
            *m.entry(key(h).to_string()).or_default() += 1;
        }
    }
    m
}

/// Added lines per file from `git show --numstat --format=`: binary files and lockfiles or
/// generated files (the git link's exclusions) are left out.
pub fn parse_numstat(out: &str) -> Vec<(String, i64)> {
    let mut v: Vec<(String, i64)> = out
        .lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, '\t');
            let added = it.next()?.parse::<i64>().ok()?;
            let _deleted = it.next()?;
            let path = it.next()?.to_string();
            (added > 0 && !git::is_excluded(&path)).then_some((path, added))
        })
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

/// Measure jobs until `budget` runs out. Repositories that no longer exist are skipped.
pub fn measure(jobs: &[Job], budget: Duration) -> Vec<Measured> {
    let started = Instant::now();
    let mut files: HashMap<(i64, String), Vec<(String, i64)>> = HashMap::new();
    let mut blames: HashMap<(i64, String, String), HashMap<String, i64>> = HashMap::new();
    let mut revs: HashMap<(i64, i64), Option<String>> = HashMap::new();
    let mut out = Vec::new();
    let mut gone: HashSet<i64> = HashSet::new();
    for j in jobs {
        if started.elapsed() > budget {
            break;
        }
        if gone.contains(&j.repo_id) {
            continue;
        }
        let root = Path::new(&j.root);
        if !root.is_dir() {
            gone.insert(j.repo_id);
            continue;
        }
        let at = j.ts + j.horizon * DAY;
        let rev = revs
            .entry((j.repo_id, at))
            .or_insert_with(|| {
                let before = format!("--before={}", at / 1000);
                git::run(root, &["rev-list", "-1", "--first-parent", &before, "HEAD"])
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .clone();
        let fs = files
            .entry((j.repo_id, j.hash.clone()))
            .or_insert_with(|| {
                git::run(
                    root,
                    &["show", "--numstat", "--format=", "--no-renames", &j.hash],
                )
                .map(|o| parse_numstat(&o))
                .unwrap_or_default()
            })
            .clone();
        let added: i64 = fs.iter().map(|f| f.1).sum();
        let on_line = rev.as_deref().is_some_and(|r| {
            git::run(root, &["merge-base", "--is-ancestor", &j.hash, r]).is_some()
        });
        let alive = if !on_line {
            None
        } else {
            let r = rev.clone().unwrap_or_default();
            let mut alive = 0;
            for (path, _) in fs.iter().take(MAX_FILES) {
                let counts = blames
                    .entry((j.repo_id, r.clone(), path.clone()))
                    .or_insert_with(|| {
                        git::run(root, &["blame", "--root", "-l", "-s", &r, "--", path])
                            .map(|o| count_blame(&o))
                            .unwrap_or_default()
                    });
                alive += counts.get(key(&j.hash)).copied().unwrap_or(0);
            }
            Some(alive.min(added))
        };
        out.push(Measured {
            repo_id: j.repo_id,
            hash: j.hash.clone(),
            horizon: j.horizon,
            added,
            alive,
        });
    }
    out
}

pub fn store(tx: &Transaction, m: &[Measured]) -> Result<()> {
    let mut ins = tx.prepare_cached(
        "INSERT OR REPLACE INTO code_survival(repo_id, hash, horizon, added, alive)
         VALUES(?1, ?2, ?3, ?4, ?5)",
    )?;
    for x in m {
        ins.execute(params![x.repo_id, x.hash, x.horizon, x.added, x.alive])?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------- query

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SurvivalPoint {
    pub days: i64,
    /// Lines added in the linked commits (each commit weighted by the sessions' share of it).
    pub added: f64,
    /// Of those, still there `days` days later.
    pub alive: f64,
    /// alive ÷ added; `None` before anything is measured.
    #[ts(optional)]
    pub rate: Option<f64>,
    /// Commits measured.
    pub commits: i64,
    /// Commits old enough but not measured yet.
    pub pending: i64,
    /// Commits not on the main line by then (left out).
    pub unmerged: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SurvivalRow {
    /// A project name or a tool id.
    pub name: String,
    /// One point per horizon.
    pub points: Vec<SurvivalPoint>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Survival {
    /// Whether the git link is on (set by the caller); without it nothing is measured.
    pub git_link: bool,
    pub total: Vec<SurvivalPoint>,
    pub projects: Vec<SurvivalRow>,
    pub tools: Vec<SurvivalRow>,
    /// Linked commits in the filter.
    pub linked: i64,
}

#[derive(Default, Clone)]
struct Acc {
    added: f64,
    alive: f64,
    commits: HashSet<(i64, String)>,
    pending: HashSet<(i64, String)>,
    unmerged: HashSet<(i64, String)>,
}

fn points(a: &[Acc]) -> Vec<SurvivalPoint> {
    HORIZONS
        .iter()
        .zip(a)
        .map(|(d, x)| SurvivalPoint {
            days: *d,
            added: x.added,
            alive: x.alive,
            rate: (x.added > 0.0).then_some(x.alive / x.added),
            commits: x.commits.len() as i64,
            pending: x.pending.len() as i64,
            unmerged: x.unmerged.len() as i64,
        })
        .collect()
}

/// Survival of the lines of commits linked to the sessions in the filter, overall, by project
/// and by tool.
pub fn survival(conn: &Connection, f: &Filters, now: i64) -> Result<Survival> {
    let w = Where::new(f, true, true);
    let sql = format!(
        "SELECT s.source, COALESCE(s.project_name, ''), sc.repo_id, sc.hash, sc.share, c.ts
         FROM session s
         JOIN session_commit sc ON sc.source = s.source AND sc.session_id = s.session_id
         JOIN git_commit c ON c.repo_id = sc.repo_id AND c.hash = sc.hash
         WHERE s.rowid IN (SELECT rowid FROM session {})",
        w.sql
    );
    let mut measured: HashMap<(i64, String, i64), (i64, Option<i64>)> = HashMap::new();
    {
        let mut st =
            conn.prepare("SELECT repo_id, hash, horizon, added, alive FROM code_survival")?;
        let mut q = st.query([])?;
        while let Some(r) = q.next()? {
            measured.insert((r.get(0)?, r.get(1)?, r.get(2)?), (r.get(3)?, r.get(4)?));
        }
    }
    let n = HORIZONS.len();
    let mut total = vec![Acc::default(); n];
    let mut projects: BTreeMap<String, Vec<Acc>> = BTreeMap::new();
    let mut tools: BTreeMap<String, Vec<Acc>> = BTreeMap::new();
    let mut linked: HashSet<(i64, String)> = HashSet::new();
    let mut st = conn.prepare(&sql)?;
    let mut q = st.query(params_from_iter(w.params.iter()))?;
    while let Some(r) = q.next()? {
        let source: String = r.get(0)?;
        let project: String = r.get(1)?;
        let commit: (i64, String) = (r.get(2)?, r.get(3)?);
        let share: f64 = r.get(4)?;
        let ts: i64 = r.get(5)?;
        linked.insert(commit.clone());
        let p = projects
            .entry(project)
            .or_insert_with(|| vec![Acc::default(); n]);
        let t = tools
            .entry(source)
            .or_insert_with(|| vec![Acc::default(); n]);
        for (i, h) in HORIZONS.iter().enumerate() {
            if ts + h * DAY > now {
                continue;
            }
            for a in [&mut total[i], &mut p[i], &mut t[i]] {
                match measured.get(&(commit.0, commit.1.clone(), *h)) {
                    None => {
                        a.pending.insert(commit.clone());
                    }
                    Some((_, None)) => {
                        a.unmerged.insert(commit.clone());
                    }
                    Some((added, Some(alive))) => {
                        a.added += *added as f64 * share;
                        a.alive += *alive as f64 * share;
                        a.commits.insert(commit.clone());
                    }
                }
            }
        }
    }
    let rows = |m: BTreeMap<String, Vec<Acc>>| {
        let mut v: Vec<SurvivalRow> = m
            .into_iter()
            .map(|(name, a)| SurvivalRow {
                name,
                points: points(&a),
            })
            .filter(|r| r.points.iter().any(|p| p.added > 0.0))
            .collect();
        v.sort_by(|a, b| b.points[0].added.total_cmp(&a.points[0].added));
        v
    };
    Ok(Survival {
        git_link: false,
        total: points(&total),
        projects: rows(projects),
        tools: rows(tools),
        linked: linked.len() as i64,
    })
}

#[cfg(test)]
mod tests;
