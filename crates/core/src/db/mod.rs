//! MyAIStats' own SQLite database (in the app data dir). Never holds message text.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

use crate::merge::merge_event;
use crate::model::{FileCursor, LimitSnapshot, Tokens, UsageEvent};
use crate::pricing::{normalize_model, PriceBook};
use crate::tz::Bucketer;

mod prices;
pub(crate) mod schema;
pub use prices::PriceOverride;
pub use schema::migrate;
pub use schema::SCHEMA_VERSION;

pub struct Db {
    pub conn: Connection,
}

/// What changed during a write batch, so derived tables can be refreshed incrementally.
#[derive(Debug, Default, Clone)]
pub struct Dirty {
    pub sessions: HashSet<(String, String)>,
    pub days: BTreeSet<i64>,
    pub inserted: u64,
    pub updated: u64,
}

impl Dirty {
    pub fn merge(&mut self, o: Dirty) {
        self.sessions.extend(o.sessions);
        self.days.extend(o.days);
        self.inserted += o.inserted;
        self.updated += o.updated;
    }
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty() && self.days.is_empty()
    }
}

#[derive(Debug, Clone, Default)]
pub struct SourceFileRow {
    pub id: i64,
    pub path: String,
    pub source: String,
    pub cursor: Option<FileCursor>,
    pub parser_version: i64,
    pub last_error: Option<String>,
}

/// Everything needed to turn a parsed event into a row.
pub struct RowCtx<'a> {
    pub bucketer: &'a Bucketer,
    pub prices: &'a PriceBook,
    pub machine: &'a str,
    pub file_id: Option<i64>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    /// Our own database, read-only (MCP server): opened with `SQLITE_OPEN_READ_ONLY` and
    /// `query_only`, never migrated. A database from another app version is refused.
    /// Returns the private copy guard when the file had to be copied (see [`crate::sqlite_ro`]).
    pub fn open_read_only(path: &Path) -> Result<(Self, Option<tempfile::TempDir>)> {
        if !path.exists() {
            anyhow::bail!("no MyAIStats database at {}", path.display());
        }
        let (conn, guard) = crate::sqlite_ro::open(path)?.into_parts();
        Ok((Self::init_read_only(conn)?, guard))
    }

    /// A second read-only connection to the same file (or to the private copy).
    pub fn reopen_read_only(&self) -> Result<Self> {
        let path = self
            .conn
            .path()
            .filter(|p| !p.is_empty())
            .ok_or_else(|| anyhow::anyhow!("in-memory database"))?
            .to_string();
        let conn = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Self::init_read_only(conn)
    }

    fn init_read_only(conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if v != schema::SCHEMA_VERSION {
            anyhow::bail!(
                "the database is from another MyAIStats version (schema {v}, expected {}); open the app once",
                schema::SCHEMA_VERSION
            );
        }
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; \
             PRAGMA temp_store=MEMORY; PRAGMA cache_size=-65536;",
        )?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        schema::migrate(&conn)?;
        Ok(Self { conn })
    }

    // ---------------------------------------------------------------- settings

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM setting WHERE key=?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO setting(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------------- source files

    pub fn get_source_file(&self, path: &str) -> Result<Option<SourceFileRow>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, path, source, cursor, parser_version, last_error FROM source_file WHERE path=?1",
                [path],
                |r| {
                    let cursor: Option<String> = r.get(3)?;
                    Ok(SourceFileRow {
                        id: r.get(0)?,
                        path: r.get(1)?,
                        source: r.get(2)?,
                        cursor: cursor.and_then(|c| serde_json::from_str(&c).ok()),
                        parser_version: r.get(4)?,
                        last_error: r.get(5)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn all_source_files(&self) -> Result<Vec<SourceFileRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, path, source, cursor, parser_version, last_error FROM source_file",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let cursor: Option<String> = r.get(3)?;
                Ok(SourceFileRow {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    source: r.get(2)?,
                    cursor: cursor.and_then(|c| serde_json::from_str(&c).ok()),
                    parser_version: r.get(4)?,
                    last_error: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ---------------------------------------------------------------- writes

    pub fn transaction(&mut self) -> Result<Transaction<'_>> {
        Ok(self.conn.transaction()?)
    }

    /// Record a file and its cursor. Returns the file id.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_source_file(
        tx: &Transaction,
        path: &str,
        source: &str,
        machine: &str,
        cursor: &FileCursor,
        parser_version: u32,
        last_error: Option<&str>,
        events: u64,
        skipped: u64,
    ) -> Result<i64> {
        let cursor_json = serde_json::to_string(cursor)?;
        tx.execute(
            "INSERT INTO source_file(path, source, machine, size, mtime, head_hash, cursor, parser_version, last_error, events, skipped, last_parsed_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
             ON CONFLICT(path) DO UPDATE SET source=excluded.source, machine=excluded.machine, size=excluded.size,
               mtime=excluded.mtime, head_hash=excluded.head_hash, cursor=excluded.cursor,
               parser_version=excluded.parser_version, last_error=excluded.last_error,
               events=source_file.events + excluded.events, skipped=source_file.skipped + excluded.skipped,
               last_parsed_at=excluded.last_parsed_at",
            params![
                path,
                source,
                machine,
                cursor.size as i64,
                cursor.mtime_ms,
                cursor.head_hash,
                cursor_json,
                parser_version,
                last_error,
                events as i64,
                skipped as i64,
                now_ms()
            ],
        )?;
        Ok(
            tx.query_row("SELECT id FROM source_file WHERE path=?1", [path], |r| {
                r.get(0)
            })?,
        )
    }

    /// Reset counters of a file that will be re-read from the start.
    pub fn reset_file_counters(tx: &Transaction, path: &str) -> Result<()> {
        tx.execute(
            "UPDATE source_file SET events=0, skipped=0 WHERE path=?1",
            [path],
        )?;
        Ok(())
    }

    pub fn set_file_error(&self, path: &str, source: &str, machine: &str, err: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO source_file(path, source, machine, last_error, parser_version, last_parsed_at) VALUES(?1,?2,?3,?4,0,?5)
             ON CONFLICT(path) DO UPDATE SET last_error=excluded.last_error, last_parsed_at=excluded.last_parsed_at",
            params![path, source, machine, err, now_ms()],
        )?;
        Ok(())
    }

    /// Insert or merge events. Same dedup key → merged (see [`crate::merge`]).
    pub fn upsert_events(tx: &Transaction, events: &[UsageEvent], ctx: &RowCtx) -> Result<Dirty> {
        let mut dirty = Dirty::default();
        let mut insert = tx.prepare_cached(
            "INSERT INTO usage_event(dedup_key, source, machine, session_id, project_path, project_name, model_raw, model,
                provider, ts, day, hour, dow, input, output, reasoning, cache_read, cache_write_5m, cache_write_1h,
                cost_reported, cost_api, price_source, is_subagent, is_fast, quality, file_id)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)
             ON CONFLICT(dedup_key) DO NOTHING",
        )?;
        for ev in events {
            let model = normalize_model(&ev.model_raw);
            let (day, hour, dow) = ctx.bucketer.bucket(ev.ts);
            let (cost, price_source) =
                ctx.prices
                    .cost_for(&ev.source, &ev.model_raw, &ev.tokens, ev.is_fast);
            let project_name = ev.project_path.as_deref().map(crate::project::project_name);
            let n = insert.execute(params![
                ev.dedup_key,
                ev.source,
                ctx.machine,
                ev.session_id,
                ev.project_path,
                project_name,
                ev.model_raw,
                model,
                ev.provider,
                ev.ts,
                day,
                hour,
                dow,
                ev.tokens.input,
                ev.tokens.output,
                ev.tokens.reasoning,
                ev.tokens.cache_read,
                ev.tokens.cache_write_5m,
                ev.tokens.cache_write_1h,
                ev.cost_reported,
                cost,
                price_source,
                ev.is_subagent,
                ev.is_fast,
                ev.quality,
                ctx.file_id,
            ])?;
            if n == 1 {
                dirty.inserted += 1;
                dirty.days.insert(day);
                if let Some(s) = &ev.session_id {
                    dirty.sessions.insert((ev.source.clone(), s.clone()));
                }
                continue;
            }
            // Duplicate: merge with the stored copy.
            let Some(mut stored) = load_event(tx, &ev.dedup_key)? else {
                continue;
            };
            let before = stored.clone();
            merge_event(&mut stored, ev);
            if stored == before {
                continue;
            }
            let (old_day, _, _) = ctx.bucketer.bucket(before.ts);
            let (day, hour, dow) = ctx.bucketer.bucket(stored.ts);
            let (cost, price_source) = ctx.prices.cost_for(
                &stored.source,
                &stored.model_raw,
                &stored.tokens,
                stored.is_fast,
            );
            tx.execute(
                "UPDATE usage_event SET ts=?2, day=?3, hour=?4, dow=?5, input=?6, output=?7, reasoning=?8, cache_read=?9,
                    cache_write_5m=?10, cache_write_1h=?11, is_fast=?12, quality=?13, model_raw=?14, model=?15,
                    cost_api=?16, price_source=?17, cost_reported=?18, session_id=?19, project_path=?20,
                    project_name=?21, is_subagent=?22
                 WHERE dedup_key=?1",
                params![
                    stored.dedup_key,
                    stored.ts,
                    day,
                    hour,
                    dow,
                    stored.tokens.input,
                    stored.tokens.output,
                    stored.tokens.reasoning,
                    stored.tokens.cache_read,
                    stored.tokens.cache_write_5m,
                    stored.tokens.cache_write_1h,
                    stored.is_fast,
                    stored.quality,
                    stored.model_raw,
                    normalize_model(&stored.model_raw),
                    cost,
                    price_source,
                    stored.cost_reported,
                    stored.session_id,
                    stored.project_path,
                    stored.project_path.as_deref().map(crate::project::project_name),
                    stored.is_subagent,
                ],
            )?;
            dirty.updated += 1;
            dirty.days.insert(day);
            dirty.days.insert(old_day);
            if let Some(s) = &stored.session_id {
                dirty.sessions.insert((stored.source.clone(), s.clone()));
            }
        }
        Ok(dirty)
    }

    pub fn insert_limits(tx: &Transaction, limits: &[LimitSnapshot]) -> Result<()> {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO limit_snapshot(tool, window, used_percent, window_minutes, resets_at, observed_at, is_estimate, origin, plan)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(tool, window, origin, observed_at) DO UPDATE SET used_percent=excluded.used_percent,
               resets_at=excluded.resets_at, plan=excluded.plan, window_minutes=excluded.window_minutes",
        )?;
        for l in limits {
            stmt.execute(params![
                l.tool,
                l.window,
                l.used_percent,
                l.window_minutes,
                l.resets_at,
                l.observed_at,
                l.is_estimate,
                l.origin,
                l.plan
            ])?;
        }
        Ok(())
    }

    // ---------------------------------------------------------------- derived tables

    /// Rebuild materialised sessions for the given (source, session_id) pairs.
    ///
    /// Active time = sum of gaps between consecutive events shorter than 15 minutes.
    pub fn rebuild_sessions(tx: &Transaction, keys: &HashSet<(String, String)>) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS dirty_session(source TEXT, session_id TEXT, PRIMARY KEY(source, session_id)); DELETE FROM dirty_session;")?;
        {
            let mut ins = tx.prepare_cached("INSERT OR IGNORE INTO dirty_session VALUES(?1,?2)")?;
            for (s, id) in keys {
                ins.execute(params![s, id])?;
            }
        }
        tx.execute_batch(SESSION_REBUILD_SQL)?;
        tx.execute_batch(SEARCH_REFRESH_SQL)?;
        crate::tags::apply_rules_if_any(tx)?;
        Ok(())
    }

    /// Re-index the search text of some sessions (tags, notes or commits changed).
    pub fn refresh_search(tx: &Transaction, keys: &[(String, String)]) -> Result<()> {
        tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS dirty_session(source TEXT, session_id TEXT, PRIMARY KEY(source, session_id)); DELETE FROM dirty_session;")?;
        {
            let mut ins = tx.prepare_cached("INSERT OR IGNORE INTO dirty_session VALUES(?1,?2)")?;
            for (s, id) in keys {
                ins.execute(params![s, id])?;
            }
        }
        tx.execute_batch(SEARCH_REFRESH_SQL)?;
        Ok(())
    }

    /// Re-index every session.
    pub fn refresh_all_search(tx: &Transaction) -> Result<()> {
        tx.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS dirty_session(source TEXT, session_id TEXT, PRIMARY KEY(source, session_id));
             DELETE FROM dirty_session;
             INSERT INTO dirty_session SELECT source, session_id FROM session;",
        )?;
        tx.execute_batch(SEARCH_REFRESH_SQL)?;
        Ok(())
    }

    /// Rebuild every session (after a full re-parse or time-zone change).
    pub fn rebuild_all_sessions(tx: &Transaction) -> Result<()> {
        tx.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS dirty_session(source TEXT, session_id TEXT, PRIMARY KEY(source, session_id));
             DELETE FROM dirty_session;
             INSERT INTO dirty_session SELECT DISTINCT source, session_id FROM usage_event WHERE session_id IS NOT NULL;",
        )?;
        tx.execute_batch(SESSION_REBUILD_SQL)?;
        tx.execute_batch(SEARCH_REFRESH_SQL)?;
        crate::tags::apply_rules_if_any(tx)?;
        Ok(())
    }

    /// Rebuild hourly rollups for the given local days.
    pub fn rebuild_rollups(tx: &Transaction, days: &BTreeSet<i64>) -> Result<()> {
        if days.is_empty() {
            return Ok(());
        }
        // Contiguous ranges keep this to a few statements even for a full history.
        let mut ranges: Vec<(i64, i64)> = Vec::new();
        for &d in days {
            match ranges.last_mut() {
                Some((_, end)) if *end + 1 == d => *end = d,
                _ => ranges.push((d, d)),
            }
        }
        for (a, b) in ranges {
            tx.execute(
                "DELETE FROM daily_rollup WHERE day BETWEEN ?1 AND ?2",
                params![a, b],
            )?;
            tx.execute(
                &format!("{ROLLUP_INSERT_SQL} WHERE day BETWEEN ?1 AND ?2 {ROLLUP_GROUP_SQL}"),
                params![a, b],
            )?;
        }
        crate::interop::apply(tx)
    }

    pub fn rebuild_all_rollups(tx: &Transaction) -> Result<()> {
        tx.execute("DELETE FROM daily_rollup", [])?;
        tx.execute(&format!("{ROLLUP_INSERT_SQL} {ROLLUP_GROUP_SQL}"), [])?;
        crate::interop::apply(tx)
    }

    /// Recompute local day/hour for every event (time-zone change) and rebuild derived data.
    pub fn rebucket_all(&mut self, bucketer: &Bucketer) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut sel = tx.prepare("SELECT id, ts FROM usage_event")?;
            let mut upd =
                tx.prepare("UPDATE usage_event SET day=?2, hour=?3, dow=?4 WHERE id=?1")?;
            let rows: Vec<(i64, i64)> = sel
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (id, ts) in rows {
                let (d, h, w) = bucketer.bucket(ts);
                upd.execute(params![id, d, h, w])?;
            }
        }
        Self::rebuild_all_rollups(&tx)?;
        Self::rebuild_all_sessions(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Recompute API-equivalent cost of every event (after a price update).
    pub fn reprice_all(&mut self, prices: &PriceBook) -> Result<u64> {
        let tx = self.conn.transaction()?;
        let mut changed = 0;
        {
            let mut sel = tx.prepare(
                "SELECT id, source, model_raw, input, output, reasoning, cache_read, cache_write_5m, cache_write_1h, is_fast, cost_api, price_source FROM usage_event",
            )?;
            let mut upd =
                tx.prepare("UPDATE usage_event SET cost_api=?2, price_source=?3 WHERE id=?1")?;
            let mut rows = sel.query([])?;
            let mut pending: Vec<(i64, Option<f64>, &'static str)> = Vec::new();
            while let Some(r) = rows.next()? {
                let tokens = Tokens {
                    input: r.get(3)?,
                    output: r.get(4)?,
                    reasoning: r.get(5)?,
                    cache_read: r.get(6)?,
                    cache_write_5m: r.get(7)?,
                    cache_write_1h: r.get(8)?,
                };
                let source: String = r.get(1)?;
                let model_raw: String = r.get(2)?;
                let (c, ps) = prices.cost_for(&source, &model_raw, &tokens, r.get::<_, bool>(9)?);
                let old: Option<f64> = r.get(10)?;
                let old_ps: String = r.get(11)?;
                let same = match (old, c) {
                    (Some(a), Some(b)) => (a - b).abs() < 1e-12,
                    (None, None) => true,
                    _ => false,
                };
                if !same || old_ps != ps {
                    pending.push((r.get(0)?, c, ps));
                }
            }
            drop(rows);
            for (id, c, ps) in pending {
                upd.execute(params![id, c, ps])?;
                changed += 1;
            }
        }
        if changed > 0 {
            Self::rebuild_all_rollups(&tx)?;
            Self::rebuild_all_sessions(&tx)?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Delete events of one source (e.g. after removing an import).
    pub fn delete_source(&mut self, source: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM usage_event WHERE source=?1", [source])?;
        tx.execute("DELETE FROM session WHERE source=?1", [source])?;
        tx.execute("DELETE FROM source_file WHERE source=?1", [source])?;
        tx.execute(
            "DELETE FROM request_timing WHERE event_key NOT IN (SELECT dedup_key FROM usage_event)",
            [],
        )?;
        tx.execute("DELETE FROM tool_call WHERE source=?1", [source])?;
        tx.execute("DELETE FROM api_error WHERE source=?1", [source])?;
        tx.execute("DELETE FROM session_mark WHERE source=?1", [source])?;
        tx.execute(
            "DELETE FROM event_agent WHERE event_key NOT IN (SELECT dedup_key FROM usage_event)",
            [],
        )?;
        Self::rebuild_all_rollups(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn event_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT count(*) FROM usage_event", [], |r| r.get(0))?)
    }
}

fn load_event(tx: &Transaction, key: &str) -> Result<Option<UsageEvent>> {
    Ok(tx
        .query_row(
            "SELECT dedup_key, source, session_id, project_path, model_raw, provider, ts, input, output, reasoning,
                    cache_read, cache_write_5m, cache_write_1h, cost_reported, is_subagent, is_fast, quality
             FROM usage_event WHERE dedup_key=?1",
            [key],
            |r| {
                Ok(UsageEvent {
                    dedup_key: r.get(0)?,
                    source: r.get(1)?,
                    session_id: r.get(2)?,
                    project_path: r.get(3)?,
                    model_raw: r.get(4)?,
                    provider: r.get(5)?,
                    ts: r.get(6)?,
                    tokens: Tokens {
                        input: r.get(7)?,
                        output: r.get(8)?,
                        reasoning: r.get(9)?,
                        cache_read: r.get(10)?,
                        cache_write_5m: r.get(11)?,
                        cache_write_1h: r.get(12)?,
                    },
                    cost_reported: r.get(13)?,
                    is_subagent: r.get(14)?,
                    is_fast: r.get(15)?,
                    quality: r.get(16)?,
                    replace: false,
                })
            },
        )
        .optional()?)
}

const ROLLUP_INSERT_SQL: &str = "INSERT INTO daily_rollup(day, hour, dow, source, model, project_name, machine, events, sessions,
      input, output, reasoning, cache_read, cache_write_5m, cache_write_1h, cost_api, cost_reported, cost_best, unpriced_events)
    SELECT day, hour, dow, source, model, COALESCE(project_name, ''), machine, count(*), count(DISTINCT session_id),
      sum(input), sum(output), sum(reasoning), sum(cache_read), sum(cache_write_5m), sum(cache_write_1h),
      sum(COALESCE(cost_api, 0)), sum(COALESCE(cost_reported, 0)), sum(COALESCE(cost_reported, cost_api, 0)),
      sum(CASE WHEN cost_api IS NULL THEN 1 ELSE 0 END)
    FROM usage_event";
const ROLLUP_GROUP_SQL: &str =
    "GROUP BY day, hour, dow, source, model, COALESCE(project_name, ''), machine";

/// Search text of every session in `dirty_session`: tool, project, path, model, tags, note and
/// commit subjects. Only our own metadata; nothing a tool wrote as conversation text.
pub(crate) const SEARCH_REFRESH_SQL: &str = "
INSERT OR IGNORE INTO session_key(source, session_id) SELECT source, session_id FROM dirty_session;
DELETE FROM session_fts WHERE rowid IN
    (SELECT k.id FROM session_key k JOIN dirty_session d ON d.source = k.source AND d.session_id = k.session_id);
INSERT INTO session_fts(rowid, text)
SELECT k.id,
    replace(s.source, '_', ' ') || ' ' || s.session_id || ' ' || COALESCE(s.project_name, '') || ' ' || COALESCE(s.project_path, '') || ' '
    || COALESCE(s.main_model, '') || ' ' || s.machine || ' '
    || COALESCE((SELECT group_concat(t.name, ' ') FROM session_tag st JOIN tag t ON t.id = st.tag_id
                 WHERE st.source = s.source AND st.session_id = s.session_id), '') || ' '
    || COALESCE((SELECT note FROM session_note n WHERE n.source = s.source AND n.session_id = s.session_id), '') || ' '
    || COALESCE((SELECT group_concat(c.subject, ' ') FROM session_commit sc
                 JOIN git_commit c ON c.repo_id = sc.repo_id AND c.hash = sc.hash
                 WHERE sc.source = s.source AND sc.session_id = s.session_id), '')
FROM session s
JOIN dirty_session d ON d.source = s.source AND d.session_id = s.session_id
JOIN session_key k ON k.source = s.source AND k.session_id = s.session_id;
";

const SESSION_REBUILD_SQL: &str = "
DELETE FROM session WHERE (source, session_id) IN (SELECT source, session_id FROM dirty_session);
INSERT INTO session(source, session_id, machine, start_ts, end_ts, duration_ms, active_ms, events, input, output,
    reasoning, cache_read, cache_write_5m, cache_write_1h, total_tokens, cost_api, cost_reported, cost_best,
    main_model, project_path, project_name, start_day, has_subagents)
WITH ev AS (
    SELECT e.source, e.session_id, e.machine, e.ts, e.model, e.project_path, e.project_name, e.day, e.is_subagent,
           e.input, e.output, e.reasoning, e.cache_read, e.cache_write_5m, e.cache_write_1h, e.cost_api, e.cost_reported,
           e.ts - LAG(e.ts) OVER (PARTITION BY e.source, e.session_id ORDER BY e.ts) AS gap
    FROM usage_event e JOIN dirty_session d ON d.source = e.source AND d.session_id = e.session_id
),
agg AS (
    SELECT source, session_id, max(machine) AS machine, min(ts) AS start_ts, max(ts) AS end_ts,
        sum(CASE WHEN gap IS NOT NULL AND gap < 900000 THEN gap ELSE 0 END) AS active_ms, count(*) AS events,
        sum(input) AS input, sum(output) AS output, sum(reasoning) AS reasoning, sum(cache_read) AS cache_read,
        sum(cache_write_5m) AS cache_write_5m, sum(cache_write_1h) AS cache_write_1h,
        sum(COALESCE(cost_api, 0)) AS cost_api, sum(COALESCE(cost_reported, 0)) AS cost_reported,
        sum(COALESCE(cost_reported, cost_api, 0)) AS cost_best, min(day) AS start_day, max(is_subagent) AS has_subagents
    FROM ev GROUP BY source, session_id
),
mm AS (
    SELECT source, session_id, model FROM (
        SELECT source, session_id, model,
            ROW_NUMBER() OVER (PARTITION BY source, session_id
                ORDER BY sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h) DESC) AS rn
        FROM ev GROUP BY source, session_id, model
    ) WHERE rn = 1
),
pp AS (
    SELECT source, session_id, project_path, project_name FROM (
        SELECT source, session_id, project_path, project_name,
            ROW_NUMBER() OVER (PARTITION BY source, session_id ORDER BY count(*) DESC) AS rn
        FROM ev WHERE project_path IS NOT NULL GROUP BY source, session_id, project_path, project_name
    ) WHERE rn = 1
)
SELECT a.source, a.session_id, a.machine, a.start_ts, a.end_ts, a.end_ts - a.start_ts, a.active_ms, a.events,
    a.input, a.output, a.reasoning, a.cache_read, a.cache_write_5m, a.cache_write_1h,
    a.input + a.output + a.reasoning + a.cache_read + a.cache_write_5m + a.cache_write_1h,
    a.cost_api, a.cost_reported, a.cost_best, mm.model, pp.project_path, pp.project_name, a.start_day, a.has_subagents
FROM agg a
LEFT JOIN mm ON mm.source = a.source AND mm.session_id = a.session_id
LEFT JOIN pp ON pp.source = a.source AND pp.session_id = a.session_id;
";
