//! Discovery + incremental parsing + storage.
//!
//! A scan lists every file of every enabled source (this computer, running WSL distros and
//! user-added folders), skips files whose size/mtime match the stored cursor, parses the rest
//! in parallel and writes them in batched transactions. Derived tables (sessions, rollups) are
//! refreshed only for the sessions and days that changed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;
use ts_rs::TS;

use anyhow::Result;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::db::{Db, Dirty, RowCtx};
use crate::env::{wsl_homes, Env, ExtraPath, Os};
use crate::model::{FileCursor, ParseOutput, SkipStats};
use crate::pricing::PriceBook;
use crate::sources::{self, Source};
use crate::tz::Bucketer;
use crate::util::whole_file_cursor;

/// Files parsed per write transaction.
const BATCH: usize = 256;

/// Per-source user settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceSettings {
    /// `None` = default (enabled, unless the source is import-only).
    pub enabled: Option<bool>,
    pub extra_paths: Vec<ExtraPath>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanSettings {
    pub sources: BTreeMap<String, SourceSettings>,
    /// Scan WSL distros that are already running (Windows only).
    pub include_wsl: bool,
}

impl ScanSettings {
    pub fn is_enabled(&self, s: &dyn Source) -> bool {
        self.sources
            .get(s.id())
            .and_then(|x| x.enabled)
            .unwrap_or(!s.is_import_only())
    }
}

/// One folder (or file) to scan for one source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanRoot {
    pub source: String,
    pub path: PathBuf,
    /// "" for this computer.
    pub machine: String,
    pub user_added: bool,
}

/// Every root to scan given the environment and settings.
pub fn plan_roots(env: &Env, settings: &ScanSettings) -> Vec<ScanRoot> {
    let mut envs = vec![env.clone()];
    if settings.include_wsl && env.os == Os::Windows {
        for (distro, home) in wsl_homes() {
            let mut e = Env::with_home(home, Os::Linux);
            e.machine = Some(format!("wsl:{distro}"));
            e.is_wsl = true;
            envs.push(e);
        }
    }
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    for s in sources::all_sources() {
        if !settings.is_enabled(s.as_ref()) {
            continue;
        }
        for e in &envs {
            for path in s.discover(e) {
                if seen.insert((s.id(), path.clone())) {
                    roots.push(ScanRoot {
                        source: s.id().into(),
                        path,
                        machine: e.machine.clone().unwrap_or_default(),
                        user_added: false,
                    });
                }
            }
        }
        if let Some(cfg) = settings.sources.get(s.id()) {
            for x in &cfg.extra_paths {
                let path = crate::env::expand_tilde(env, &x.path.to_string_lossy());
                if seen.insert((s.id(), path.clone())) {
                    roots.push(ScanRoot {
                        source: s.id().into(),
                        path,
                        machine: x.machine.clone().unwrap_or_default(),
                        user_added: true,
                    });
                }
            }
        }
    }
    roots
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Progress {
    #[ts(type = "string")]
    pub phase: &'static str,
    pub files_done: u64,
    pub files_total: u64,
    pub events: u64,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[ts(export)]
pub struct RootDiag {
    pub path: String,
    pub machine: String,
    pub exists: bool,
    pub files: u64,
    pub user_added: bool,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[ts(export)]
pub struct SourceDiag {
    pub source: String,
    pub roots: Vec<RootDiag>,
    pub files_seen: u64,
    pub files_parsed: u64,
    pub events: u64,
    pub skipped: SkipStats,
    /// (path, message), capped.
    pub errors: Vec<(String, String)>,
    pub warnings: Vec<String>,
    pub used_sqlite_copy: bool,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[ts(export)]
pub struct ScanReport {
    pub sources: Vec<SourceDiag>,
    pub files_seen: u64,
    pub files_parsed: u64,
    pub files_unchanged: u64,
    pub events_inserted: u64,
    pub events_updated: u64,
    pub limits: u64,
    pub duration_ms: u64,
    pub cancelled: bool,
}

/// Inputs shared by a scan.
pub struct ScanCtx<'a> {
    pub bucketer: &'a Bucketer,
    pub prices: &'a PriceBook,
    pub cancel: &'a AtomicBool,
    pub progress: &'a (dyn Fn(Progress) + Sync),
}

struct Job {
    source: usize,
    path: PathBuf,
    machine: String,
    prev: Option<FileCursor>,
}

struct Done {
    job: Job,
    result: Result<ParseOutput, String>,
}

const MAX_ERRORS: usize = 20;

/// Full scan of every root.
pub fn scan(db: &mut Db, roots: &[ScanRoot], ctx: &ScanCtx) -> Result<ScanReport> {
    let all = sources::all_sources();
    let index: HashMap<&str, usize> = all.iter().enumerate().map(|(i, s)| (s.id(), i)).collect();
    let mut diags: Vec<SourceDiag> = all
        .iter()
        .map(|s| SourceDiag {
            source: s.id().into(),
            ..Default::default()
        })
        .collect();

    (ctx.progress)(Progress {
        phase: "discover",
        files_done: 0,
        files_total: 0,
        events: 0,
    });
    let mut files: Vec<(usize, PathBuf, String)> = Vec::new();
    let mut seen_paths = HashSet::new();
    for r in roots {
        let Some(&si) = index.get(r.source.as_str()) else {
            continue;
        };
        let exists = r.path.exists();
        let found = if exists {
            sources::list_files(all[si].as_ref(), &r.path)
        } else {
            Vec::new()
        };
        diags[si].roots.push(RootDiag {
            path: r.path.to_string_lossy().into(),
            machine: r.machine.clone(),
            exists,
            files: found.len() as u64,
            user_added: r.user_added,
        });
        for p in found {
            if seen_paths.insert(p.clone()) {
                files.push((si, p, r.machine.clone()));
            }
        }
    }
    scan_files(db, &all, files, diags, ctx)
}

/// Re-scan only some paths (from the file watcher). Paths that belong to no root are ignored.
pub fn scan_paths(
    db: &mut Db,
    roots: &[ScanRoot],
    paths: &[PathBuf],
    ctx: &ScanCtx,
) -> Result<ScanReport> {
    let all = sources::all_sources();
    let index: HashMap<&str, usize> = all.iter().enumerate().map(|(i, s)| (s.id(), i)).collect();
    let sets: Vec<_> = all.iter().map(|s| sources::globset(s.as_ref())).collect();
    let diags: Vec<SourceDiag> = all
        .iter()
        .map(|s| SourceDiag {
            source: s.id().into(),
            ..Default::default()
        })
        .collect();
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for p in paths {
        // A changed `-wal`/`-shm` file means its database changed.
        let p = strip_sqlite_suffix(p);
        if !p.is_file() {
            continue;
        }
        for r in roots {
            let Some(&si) = index.get(r.source.as_str()) else {
                continue;
            };
            let src = all[si].as_ref();
            let hit = if r.path == p {
                src.accept_file(&p)
            } else {
                p.starts_with(&r.path) && sources::matches(src, &sets[si], &r.path, &p)
            };
            if hit && seen.insert(p.clone()) {
                files.push((si, p.clone(), r.machine.clone()));
            }
        }
    }
    scan_files(db, &all, files, diags, ctx)
}

fn strip_sqlite_suffix(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    for suf in ["-wal", "-shm", "-journal"] {
        if let Some(base) = s.strip_suffix(suf) {
            return PathBuf::from(base);
        }
    }
    p.to_path_buf()
}

fn scan_files(
    db: &mut Db,
    all: &[Box<dyn Source>],
    files: Vec<(usize, PathBuf, String)>,
    mut diags: Vec<SourceDiag>,
    ctx: &ScanCtx,
) -> Result<ScanReport> {
    let started = Instant::now();
    let mut report = ScanReport::default();
    let stored: HashMap<String, (Option<FileCursor>, i64)> = db
        .all_source_files()?
        .into_iter()
        .map(|r| (r.path, (r.cursor, r.parser_version)))
        .collect();

    // Decide what needs parsing.
    let mut jobs = Vec::new();
    for (si, path, machine) in files {
        report.files_seen += 1;
        diags[si].files_seen += 1;
        let key = path.to_string_lossy().to_string();
        let version = all[si].parser_version() as i64;
        let prev = match stored.get(&key) {
            Some((Some(c), v)) if *v == version => Some(c.clone()),
            _ => None,
        };
        if let Some(c) = &prev {
            let now = whole_file_cursor(&path);
            if now.size == c.size && now.mtime_ms == c.mtime_ms {
                report.files_unchanged += 1;
                continue;
            }
        }
        jobs.push(Job {
            source: si,
            path,
            machine,
            prev,
        });
    }

    let total = jobs.len() as u64;
    let done_count = AtomicU64::new(0);
    let mut events_total = 0u64;
    let mut dirty = Dirty::default();
    (ctx.progress)(Progress {
        phase: "parse",
        files_done: 0,
        files_total: total,
        events: 0,
    });

    // Big files first so the parallel tail is short.
    jobs.sort_by_key(|j| {
        std::cmp::Reverse(std::fs::metadata(&j.path).map(|m| m.len()).unwrap_or(0))
    });

    let mut iter = jobs.into_iter().peekable();
    while iter.peek().is_some() {
        if ctx.cancel.load(Ordering::Relaxed) {
            report.cancelled = true;
            break;
        }
        let chunk: Vec<Job> = iter.by_ref().take(BATCH).collect();
        let parsed: Vec<Done> = chunk
            .into_par_iter()
            .map(|job| {
                let src = all[job.source].as_ref();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    src.parse_file(&job.path, job.prev.as_ref())
                }))
                .map_err(|_| "parser panicked".to_string())
                .and_then(|r| r.map_err(|e| format!("{e:#}")));
                done_count.fetch_add(1, Ordering::Relaxed);
                Done { job, result }
            })
            .collect();

        let tx = db.transaction()?;
        for d in parsed {
            let si = d.job.source;
            let src = all[si].as_ref();
            let key = d.job.path.to_string_lossy().to_string();
            match d.result {
                Ok(out) => {
                    if out.full_reparse {
                        Db::reset_file_counters(&tx, &key)?;
                    }
                    let n_events = out.events.len() as u64;
                    let file_id = Db::upsert_source_file(
                        &tx,
                        &key,
                        src.id(),
                        &d.job.machine,
                        &out.cursor,
                        src.parser_version(),
                        None,
                        n_events,
                        out.skipped.total(),
                    )?;
                    let row = RowCtx {
                        bucketer: ctx.bucketer,
                        prices: ctx.prices,
                        machine: &d.job.machine,
                        file_id: Some(file_id),
                    };
                    let dd = Db::upsert_events(&tx, &out.events, &row)?;
                    report.events_inserted += dd.inserted;
                    report.events_updated += dd.updated;
                    dirty.merge(dd);
                    Db::insert_limits(&tx, &out.limits)?;
                    report.limits += out.limits.len() as u64;
                    crate::agents::store(&tx, &out.activity)?;
                    let diag = &mut diags[si];
                    diag.files_parsed += 1;
                    diag.events += n_events;
                    diag.skipped.merge(&out.skipped);
                    for w in out.warnings {
                        if diag.warnings.len() < MAX_ERRORS && !diag.warnings.contains(&w) {
                            diag.warnings.push(w);
                        }
                    }
                    events_total += n_events;
                    report.files_parsed += 1;
                }
                Err(msg) => {
                    tracing::warn!(source = src.id(), path = %key, "parse failed: {msg}");
                    tx.execute(
                        "INSERT INTO source_file(path, source, machine, last_error, parser_version, last_parsed_at)
                         VALUES(?1,?2,?3,?4,0,?5)
                         ON CONFLICT(path) DO UPDATE SET last_error=excluded.last_error, last_parsed_at=excluded.last_parsed_at",
                        rusqlite::params![key, src.id(), d.job.machine, msg, chrono::Utc::now().timestamp_millis()],
                    )?;
                    let diag = &mut diags[si];
                    if diag.errors.len() < MAX_ERRORS {
                        diag.errors.push((key, msg));
                    }
                }
            }
        }
        tx.commit()?;
        (ctx.progress)(Progress {
            phase: "parse",
            files_done: done_count.load(Ordering::Relaxed),
            files_total: total,
            events: events_total,
        });
    }

    if !dirty.is_empty() {
        (ctx.progress)(Progress {
            phase: "aggregate",
            files_done: total,
            files_total: total,
            events: events_total,
        });
        let tx = db.transaction()?;
        Db::rebuild_sessions(&tx, &dirty.sessions)?;
        Db::rebuild_rollups(&tx, &dirty.days)?;
        tx.commit()?;
    }

    report.sources = diags;
    report.duration_ms = started.elapsed().as_millis() as u64;
    (ctx.progress)(Progress {
        phase: "done",
        files_done: total,
        files_total: total,
        events: events_total,
    });
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::test_util::fixture;

    fn ctx<'a>(b: &'a Bucketer, p: &'a PriceBook, c: &'a AtomicBool) -> ScanCtx<'a> {
        ScanCtx {
            bucketer: b,
            prices: p,
            cancel: c,
            progress: &|_| {},
        }
    }

    fn fixture_home() -> (tempfile::TempDir, Env) {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().to_path_buf();
        copy_dir(&fixture("claude_code"), &home.join(".claude"));
        copy_dir(&fixture("codex"), &home.join(".codex"));
        (d, Env::with_home(home, Os::Linux))
    }

    pub(crate) fn copy_dir(from: &Path, to: &Path) {
        for e in walkdir::WalkDir::new(from).into_iter().flatten() {
            let rel = e.path().strip_prefix(from).unwrap();
            let dst = to.join(rel);
            if e.file_type().is_dir() {
                std::fs::create_dir_all(&dst).unwrap();
            } else {
                std::fs::copy(e.path(), &dst).unwrap();
            }
        }
    }

    #[test]
    fn full_then_incremental_scan() {
        let (_d, env) = fixture_home();
        let roots = plan_roots(&env, &ScanSettings::default());
        assert!(roots.iter().any(|r| r.source == "claude_code"));
        let mut db = Db::open_in_memory().unwrap();
        let b = Bucketer::from_name("UTC");
        let p = PriceBook::empty();
        let c = AtomicBool::new(false);
        let r1 = scan(&mut db, &roots, &ctx(&b, &p, &c)).unwrap();
        assert!(r1.files_parsed >= 5, "{r1:?}");
        let n1 = db.event_count().unwrap();
        assert!(n1 > 0);
        // Resumed-session copy shares a key with the original: stored once.
        let cc: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM usage_event WHERE dedup_key='cc:msg_03:req_03'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cc, 1);
        // Sessions and rollups exist and agree with the events.
        let (ev_tokens, roll_tokens): (i64, i64) = db
            .conn
            .query_row(
                "SELECT (SELECT SUM(input+output+reasoning+cache_read+cache_write_5m+cache_write_1h) FROM usage_event),
                        (SELECT SUM(input+output+reasoning+cache_read+cache_write_5m+cache_write_1h) FROM daily_rollup)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(ev_tokens, roll_tokens);
        let sessions: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM session", [], |r| r.get(0))
            .unwrap();
        assert!(sessions >= 3);

        // Second scan: nothing changed.
        let r2 = scan(&mut db, &roots, &ctx(&b, &p, &c)).unwrap();
        assert_eq!(r2.files_parsed, 0);
        assert_eq!(r2.files_unchanged, r1.files_seen);
        assert_eq!(db.event_count().unwrap(), n1);
    }

    #[test]
    fn disabled_source_is_not_planned() {
        let (_d, env) = fixture_home();
        let mut s = ScanSettings::default();
        s.sources.insert(
            "codex".into(),
            SourceSettings {
                enabled: Some(false),
                ..Default::default()
            },
        );
        let roots = plan_roots(&env, &s);
        assert!(roots.iter().all(|r| r.source != "codex"));
    }

    #[test]
    fn extra_path_carries_machine_label() {
        let (d, env) = fixture_home();
        let other = d.path().join("laptop-claude");
        copy_dir(&fixture("claude_code/projects"), &other);
        let mut s = ScanSettings::default();
        s.sources.insert(
            "claude_code".into(),
            SourceSettings {
                enabled: None,
                extra_paths: vec![ExtraPath {
                    path: other.clone(),
                    machine: Some("laptop".into()),
                }],
            },
        );
        let roots = plan_roots(&env, &s);
        let mut db = Db::open_in_memory().unwrap();
        let b = Bucketer::from_name("UTC");
        let p = PriceBook::empty();
        let c = AtomicBool::new(false);
        scan(&mut db, &roots, &ctx(&b, &p, &c)).unwrap();
        let files: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM source_file WHERE machine='laptop'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(files > 0);
    }

    #[test]
    fn watcher_paths_rescan_appended_file() {
        let (_d, env) = fixture_home();
        let roots = plan_roots(&env, &ScanSettings::default());
        let mut db = Db::open_in_memory().unwrap();
        let b = Bucketer::from_name("UTC");
        let p = PriceBook::empty();
        let c = AtomicBool::new(false);
        scan(&mut db, &roots, &ctx(&b, &p, &c)).unwrap();
        let before = db.event_count().unwrap();
        let f = env
            .home
            .join(".claude/projects/-home-demo-app/session-b-resumed.jsonl");
        use std::io::Write;
        let mut h = std::fs::OpenOptions::new().append(true).open(&f).unwrap();
        writeln!(h, r#"{{"type":"assistant","sessionId":"sess-b","cwd":"/home/demo/app","timestamp":"2025-01-10T12:00:00.000Z","requestId":"req_99","message":{{"id":"msg_99","model":"claude-sonnet-4-5-20250929","usage":{{"input_tokens":5,"output_tokens":7}}}}}}"#).unwrap();
        drop(h);
        let r = scan_paths(
            &mut db,
            &roots,
            &[f, env.home.join("unrelated.txt")],
            &ctx(&b, &p, &c),
        )
        .unwrap();
        assert_eq!(r.files_parsed, 1);
        assert_eq!(db.event_count().unwrap(), before + 1);
    }
}
