//! Tags and notes on sessions (F17): built-in and user tags, bulk tagging, auto-tag rules and the
//! "work types" breakdown. Notes are the user's own text, stored only in MyAIStats' database.

use std::collections::{BTreeMap, HashSet};

use anyhow::{bail, Result};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db::Db;
use crate::query::{bucket_range, bucket_start, Calendar, CostMode, Filters, Granularity, Where};

/// Longest note kept (characters).
pub const NOTE_MAX: usize = 2000;
pub const BUILTIN: [&str; 6] = [
    "bug",
    "feature",
    "refactor",
    "experiment",
    "learning",
    "docs",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Tag {
    #[ts(optional)]
    pub id: Option<i64>,
    /// For built-in tags a fixed key (`bug`, `feature`, …) the UI translates.
    pub name: String,
    /// `#rrggbb`; `None` uses the default for the tag.
    #[ts(optional)]
    pub color: Option<String>,
    #[serde(default)]
    pub builtin: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TagInfo {
    pub tag: Tag,
    pub sessions: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionKey {
    pub source: String,
    pub session_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RuleKind {
    /// Project name equals the pattern (case-insensitive).
    Project,
    /// A commit linked to the session (F1) is on a branch starting with the pattern.
    BranchPrefix,
    /// The session's tool id equals the pattern.
    Tool,
}

impl RuleKind {
    fn as_str(self) -> &'static str {
        match self {
            RuleKind::Project => "project",
            RuleKind::BranchPrefix => "branch_prefix",
            RuleKind::Tool => "tool",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "project" => RuleKind::Project,
            "branch_prefix" => RuleKind::BranchPrefix,
            "tool" => RuleKind::Tool,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TagRule {
    #[ts(optional)]
    pub id: Option<i64>,
    pub tag_id: i64,
    pub kind: RuleKind,
    pub pattern: String,
}

fn valid_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit())
}

pub fn tags(conn: &Connection) -> Result<Vec<TagInfo>> {
    let mut st = conn.prepare(
        "SELECT t.id, t.name, t.color, t.builtin,
            (SELECT count(*) FROM session_tag st WHERE st.tag_id = t.id)
         FROM tag t ORDER BY t.builtin DESC, t.id",
    )?;
    let rows = st
        .query_map([], |r| {
            Ok(TagInfo {
                tag: Tag {
                    id: Some(r.get(0)?),
                    name: r.get(1)?,
                    color: r.get(2)?,
                    builtin: r.get::<_, i64>(3)? != 0,
                },
                sessions: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Create or update a tag. Built-in tags keep their name; only the colour can change.
pub fn save_tag(conn: &Connection, t: &Tag) -> Result<i64> {
    let name = t.name.trim();
    let color = t.color.as_deref().filter(|c| valid_color(c));
    match t.id {
        Some(id) => {
            let builtin: bool = conn
                .query_row("SELECT builtin FROM tag WHERE id = ?1", [id], |r| {
                    r.get::<_, i64>(0)
                })
                .optional()?
                .map(|b| b != 0)
                .ok_or_else(|| anyhow::anyhow!("no tag {id}"))?;
            if builtin {
                conn.execute(
                    "UPDATE tag SET color = ?2 WHERE id = ?1",
                    params![id, color],
                )?;
            } else {
                if name.is_empty() || name.chars().count() > 40 {
                    bail!("a tag name needs 1–40 characters");
                }
                conn.execute(
                    "UPDATE tag SET name = ?2, color = ?3 WHERE id = ?1",
                    params![id, name, color],
                )?;
            }
            Ok(id)
        }
        None => {
            if name.is_empty() || name.chars().count() > 40 {
                bail!("a tag name needs 1–40 characters");
            }
            if BUILTIN.contains(&name.to_lowercase().as_str()) {
                bail!("{name} is a built-in tag");
            }
            conn.execute(
                "INSERT INTO tag(name, color, builtin) VALUES(?1, ?2, 0)",
                params![name, color],
            )?;
            Ok(conn.last_insert_rowid())
        }
    }
}

/// Delete a user tag (built-in tags stay). Returns the sessions that lost it.
pub fn delete_tag(tx: &Transaction, id: i64) -> Result<Vec<SessionKey>> {
    let builtin: Option<i64> = tx
        .query_row("SELECT builtin FROM tag WHERE id = ?1", [id], |r| r.get(0))
        .optional()?;
    match builtin {
        None => return Ok(Vec::new()),
        Some(1) => bail!("built-in tags cannot be deleted"),
        _ => {}
    }
    let keys = keys_with_tag(tx, id)?;
    tx.execute("DELETE FROM session_tag WHERE tag_id = ?1", [id])?;
    tx.execute("DELETE FROM tag_rule WHERE tag_id = ?1", [id])?;
    tx.execute("DELETE FROM tag WHERE id = ?1", [id])?;
    Db::refresh_search(tx, &pairs(&keys))?;
    Ok(keys)
}

fn keys_with_tag(conn: &Connection, id: i64) -> Result<Vec<SessionKey>> {
    let mut st = conn.prepare("SELECT source, session_id FROM session_tag WHERE tag_id = ?1")?;
    let rows = st
        .query_map([id], |r| {
            Ok(SessionKey {
                source: r.get(0)?,
                session_id: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn pairs(keys: &[SessionKey]) -> Vec<(String, String)> {
    keys.iter()
        .map(|k| (k.source.clone(), k.session_id.clone()))
        .collect()
}

/// Add and remove tags on many sessions at once (manual tagging).
pub fn tag_sessions(
    tx: &Transaction,
    keys: &[SessionKey],
    add: &[i64],
    remove: &[i64],
) -> Result<()> {
    {
        let mut ins = tx.prepare_cached(
            "INSERT INTO session_tag(source, session_id, tag_id, rule_id) VALUES(?1, ?2, ?3, NULL)
             ON CONFLICT(source, session_id, tag_id) DO UPDATE SET rule_id = NULL",
        )?;
        let mut del = tx.prepare_cached(
            "DELETE FROM session_tag WHERE source = ?1 AND session_id = ?2 AND tag_id = ?3",
        )?;
        for k in keys {
            for t in add {
                ins.execute(params![k.source, k.session_id, t])?;
            }
            for t in remove {
                del.execute(params![k.source, k.session_id, t])?;
            }
        }
    }
    Db::refresh_search(tx, &pairs(keys))?;
    Ok(())
}

pub fn session_tags(conn: &Connection, source: &str, session_id: &str) -> Result<Vec<i64>> {
    let mut st = conn.prepare(
        "SELECT tag_id FROM session_tag WHERE source = ?1 AND session_id = ?2 ORDER BY tag_id",
    )?;
    let rows = st
        .query_map(params![source, session_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn note(conn: &Connection, source: &str, session_id: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT note FROM session_note WHERE source = ?1 AND session_id = ?2",
            params![source, session_id],
            |r| r.get(0),
        )
        .optional()?)
}

/// Save the user's note on a session; an empty note deletes it.
pub fn set_note(
    tx: &Transaction,
    source: &str,
    session_id: &str,
    text: &str,
    now: i64,
) -> Result<()> {
    let text: String = text.trim().chars().take(NOTE_MAX).collect();
    if text.is_empty() {
        tx.execute(
            "DELETE FROM session_note WHERE source = ?1 AND session_id = ?2",
            params![source, session_id],
        )?;
    } else {
        tx.execute(
            "INSERT INTO session_note(source, session_id, note, updated_at) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(source, session_id) DO UPDATE SET note = excluded.note, updated_at = excluded.updated_at",
            params![source, session_id, text, now],
        )?;
    }
    Db::refresh_search(tx, &[(source.to_string(), session_id.to_string())])?;
    Ok(())
}

pub fn rules(conn: &Connection) -> Result<Vec<TagRule>> {
    let mut st = conn.prepare("SELECT id, tag_id, kind, pattern FROM tag_rule ORDER BY id")?;
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, tag_id, kind, pattern)| {
            Some(TagRule {
                id: Some(id),
                tag_id,
                kind: RuleKind::parse(&kind)?,
                pattern,
            })
        })
        .collect())
}

/// Create or update a rule and re-apply all rules.
pub fn save_rule(tx: &Transaction, r: &TagRule) -> Result<i64> {
    let pattern = r.pattern.trim();
    if pattern.is_empty() {
        bail!("a rule needs a pattern");
    }
    let id = match r.id {
        Some(id) => {
            tx.execute(
                "UPDATE tag_rule SET tag_id = ?2, kind = ?3, pattern = ?4 WHERE id = ?1",
                params![id, r.tag_id, r.kind.as_str(), pattern],
            )?;
            id
        }
        None => {
            tx.execute(
                "INSERT INTO tag_rule(tag_id, kind, pattern) VALUES(?1, ?2, ?3)",
                params![r.tag_id, r.kind.as_str(), pattern],
            )?;
            tx.last_insert_rowid()
        }
    };
    apply_rules(tx)?;
    Ok(id)
}

pub fn delete_rule(tx: &Transaction, id: i64) -> Result<()> {
    tx.execute("DELETE FROM tag_rule WHERE id = ?1", [id])?;
    apply_rules(tx)?;
    Ok(())
}

/// Recompute every rule-made tag: tags of deleted or changed rules go, new matches are added.
/// Tags the user set by hand are never touched. Returns the sessions whose tags changed.
pub fn apply_rules(tx: &Transaction) -> Result<usize> {
    let before = auto_tags(tx)?;
    tx.execute("DELETE FROM session_tag WHERE rule_id IS NOT NULL", [])?;
    for r in rules(tx)? {
        let id = r.id.unwrap_or_default();
        let select = match r.kind {
            RuleKind::Project => {
                "SELECT source, session_id, ?1, ?2 FROM session
                 WHERE project_name IS NOT NULL AND lower(project_name) = lower(?3)"
            }
            RuleKind::Tool => "SELECT source, session_id, ?1, ?2 FROM session WHERE source = ?3",
            RuleKind::BranchPrefix => {
                "SELECT DISTINCT sc.source, sc.session_id, ?1, ?2 FROM session_commit sc
                 JOIN git_commit c ON c.repo_id = sc.repo_id AND c.hash = sc.hash
                 WHERE c.branch IS NOT NULL AND substr(c.branch, 1, length(?3)) = ?3"
            }
        };
        tx.execute(
            &format!(
                "INSERT OR IGNORE INTO session_tag(source, session_id, tag_id, rule_id) {select}"
            ),
            params![r.tag_id, id, r.pattern],
        )?;
    }
    let after = auto_tags(tx)?;
    let changed: HashSet<(String, String)> = before
        .symmetric_difference(&after)
        .map(|(s, id, _)| (s.clone(), id.clone()))
        .collect();
    let changed: Vec<(String, String)> = changed.into_iter().collect();
    Db::refresh_search(tx, &changed)?;
    Ok(changed.len())
}

/// Re-apply the rules after sessions changed (scan, import); a no-op without rules.
pub fn apply_rules_if_any(tx: &Transaction) -> Result<()> {
    let n: i64 = tx.query_row("SELECT count(*) FROM tag_rule", [], |r| r.get(0))?;
    if n > 0 {
        apply_rules(tx)?;
    }
    Ok(())
}

fn auto_tags(conn: &Connection) -> Result<HashSet<(String, String, i64)>> {
    let mut st = conn
        .prepare("SELECT source, session_id, tag_id FROM session_tag WHERE rule_id IS NOT NULL")?;
    let rows = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

// ------------------------------------------------------------------------------- work types

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkTypeRow {
    /// `None` = sessions without any tag.
    pub tag_id: Option<i64>,
    pub sessions: i64,
    pub tokens: i64,
    pub cost: f64,
    pub avg_cost: f64,
    /// Cost per bucket, aligned with `WorkTypes::buckets`.
    pub series: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkTypes {
    pub buckets: Vec<i64>,
    pub rows: Vec<WorkTypeRow>,
}

/// Cost, tokens and sessions per tag (by session start day). A session with two tags counts
/// under both; the untagged row counts each untagged session once.
pub fn work_types(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    g: Granularity,
    cal: Calendar,
) -> Result<WorkTypes> {
    let w = Where::new(f, true, true);
    let col = mode.col();
    let sql = format!(
        "SELECT st.tag_id, s.start_day, s.total_tokens, s.{col} FROM session s
         LEFT JOIN session_tag st ON st.source = s.source AND st.session_id = s.session_id
         WHERE s.rowid IN (SELECT rowid FROM session {})",
        w.sql
    );
    let mut st = conn.prepare(&sql)?;
    type Acc = (i64, i64, f64, BTreeMap<i64, f64>);
    let mut acc: BTreeMap<Option<i64>, Acc> = BTreeMap::new();
    let (mut lo, mut hi) = (i64::MAX, i64::MIN);
    for r in st.query_map(params_from_iter(w.params), |r| {
        Ok((
            r.get::<_, Option<i64>>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, f64>(3)?,
        ))
    })? {
        let (tag, day, tokens, cost) = r?;
        lo = lo.min(day);
        hi = hi.max(day);
        let e = acc.entry(tag).or_default();
        e.0 += 1;
        e.1 += tokens;
        e.2 += cost;
        *e.3.entry(bucket_start(day, g, cal.week_starts_monday))
            .or_default() += cost;
    }
    let from = f
        .from_day
        .unwrap_or(if lo == i64::MAX { cal.today } else { lo });
    let to = f
        .to_day
        .unwrap_or(if hi == i64::MIN { cal.today } else { hi });
    let buckets = bucket_range(from, to, g, cal.week_starts_monday);
    let mut rows: Vec<WorkTypeRow> = acc
        .into_iter()
        .map(|(tag, (sessions, tokens, cost, by))| WorkTypeRow {
            tag_id: tag,
            sessions,
            tokens,
            cost,
            avg_cost: if sessions > 0 {
                cost / sessions as f64
            } else {
                0.0
            },
            series: buckets
                .iter()
                .map(|b| by.get(b).copied().unwrap_or(0.0))
                .collect(),
        })
        .collect();
    rows.sort_by(|a, b| b.cost.total_cmp(&a.cost));
    Ok(WorkTypes { buckets, rows })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Tokens, UsageEvent};
    use crate::testutil;

    fn ev(n: i64, session: &str, project: &str, source: &str, ts: i64) -> UsageEvent {
        let mut e = UsageEvent::new(source, format!("{session}-{n}"), "claude-sonnet-4-5", ts);
        e.session_id = Some(session.into());
        e.project_path = Some(format!("/home/demo/{project}"));
        e.tokens = Tokens {
            input: 1000 * (n + 1),
            output: 100,
            ..Default::default()
        };
        e.cost_reported = Some(0.5 * (n + 1) as f64);
        e
    }

    fn db() -> Db {
        let day = 20_000 * 86_400_000;
        testutil::db_with(
            &[
                ev(0, "s1", "project-a", "claude_code", day + 1000),
                ev(1, "s1", "project-a", "claude_code", day + 2000),
                ev(0, "s2", "project-b", "codex", day + 3000),
                ev(2, "s3", "project-a", "codex", day + 86_400_000),
            ],
            "UTC",
        )
    }

    fn key(s: &str, id: &str) -> SessionKey {
        SessionKey {
            source: s.into(),
            session_id: id.into(),
        }
    }

    fn bug(conn: &Connection) -> i64 {
        conn.query_row("SELECT id FROM tag WHERE name = 'bug'", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn builtin_tags_exist_and_are_protected() {
        let mut db = db();
        let t = tags(&db.conn).unwrap();
        let names: Vec<&str> = t.iter().map(|t| t.tag.name.as_str()).collect();
        assert_eq!(names, BUILTIN.to_vec());
        let id = bug(&db.conn);
        let tx = db.transaction().unwrap();
        assert!(delete_tag(&tx, id).is_err());
        assert!(save_tag(
            &tx,
            &Tag {
                id: None,
                name: "Bug".into(),
                color: None,
                builtin: false
            }
        )
        .is_err());
        // Renaming a built-in only changes its colour.
        save_tag(
            &tx,
            &Tag {
                id: Some(id),
                name: "x".into(),
                color: Some("#ff0000".into()),
                builtin: true,
            },
        )
        .unwrap();
        let t = tags(&tx).unwrap();
        assert_eq!(t[0].tag.name, "bug");
        assert_eq!(t[0].tag.color.as_deref(), Some("#ff0000"));
    }

    #[test]
    fn bulk_tagging_and_search() {
        let mut db = db();
        let bug = bug(&db.conn);
        let tx = db.transaction().unwrap();
        let mine = save_tag(
            &tx,
            &Tag {
                id: None,
                name: "payments".into(),
                color: Some("#22aa88".into()),
                builtin: false,
            },
        )
        .unwrap();
        tag_sessions(
            &tx,
            &[key("claude_code", "s1"), key("codex", "s2")],
            &[bug, mine],
            &[],
        )
        .unwrap();
        tag_sessions(&tx, &[key("codex", "s2")], &[], &[mine]).unwrap();
        set_note(&tx, "codex", "s3", "  flaky login retry  ", 1).unwrap();
        tx.commit().unwrap();
        assert_eq!(
            session_tags(&db.conn, "claude_code", "s1").unwrap(),
            vec![bug, mine]
        );
        assert_eq!(session_tags(&db.conn, "codex", "s2").unwrap(), vec![bug]);
        assert_eq!(
            note(&db.conn, "codex", "s3").unwrap().as_deref(),
            Some("flaky login retry")
        );
        let search = |q: &str| {
            let page = crate::query::sessions(
                &db.conn,
                &Filters::default(),
                CostMode::Best,
                &crate::query::SessionQuery {
                    search: Some(q.into()),
                    ..Default::default()
                },
            )
            .unwrap();
            let mut ids: Vec<String> = page.rows.into_iter().map(|r| r.session_id).collect();
            ids.sort();
            ids
        };
        assert_eq!(search("payments"), vec!["s1"]);
        assert_eq!(search("bug"), vec!["s1", "s2"]);
        assert_eq!(search("flaky log"), vec!["s3"]);
        assert_eq!(search("project-a"), vec!["s1", "s3"]);
        assert_eq!(search("proj codex"), vec!["s2", "s3"]);
        // Tag filter on the dashboards: only tagged sessions' events.
        let f = Filters {
            tags: vec![mine],
            ..Default::default()
        };
        let t = crate::query::totals(&db.conn, &f, CostMode::Best).unwrap();
        assert!((t.cost - 1.5).abs() < 1e-9, "{}", t.cost);
        assert_eq!(t.tokens.input, 3000);
    }

    #[test]
    fn auto_tag_rules_follow_the_rules() {
        let mut db = db();
        let bug = bug(&db.conn);
        let tx = db.transaction().unwrap();
        let docs: i64 = tx
            .query_row("SELECT id FROM tag WHERE name = 'docs'", [], |r| r.get(0))
            .unwrap();
        tag_sessions(&tx, &[key("codex", "s3")], &[docs], &[]).unwrap();
        let r1 = save_rule(
            &tx,
            &TagRule {
                id: None,
                tag_id: docs,
                kind: RuleKind::Project,
                pattern: "PROJECT-A".into(),
            },
        )
        .unwrap();
        save_rule(
            &tx,
            &TagRule {
                id: None,
                tag_id: bug,
                kind: RuleKind::Tool,
                pattern: "codex".into(),
            },
        )
        .unwrap();
        assert_eq!(session_tags(&tx, "claude_code", "s1").unwrap(), vec![docs]);
        assert_eq!(session_tags(&tx, "codex", "s2").unwrap(), vec![bug]);
        assert_eq!(session_tags(&tx, "codex", "s3").unwrap(), vec![bug, docs]);
        // Deleting the project rule removes its tags but keeps the hand-set one on s3.
        delete_rule(&tx, r1).unwrap();
        assert!(session_tags(&tx, "claude_code", "s1").unwrap().is_empty());
        assert_eq!(session_tags(&tx, "codex", "s3").unwrap(), vec![bug, docs]);
        // Branch rule via linked commits.
        tx.execute_batch(
            "INSERT INTO git_repo(id, root) VALUES (1, '/home/demo/project-a');
             INSERT INTO git_commit(repo_id, hash, ts, subject, added, deleted, branch)
                 VALUES (1, 'abc', 0, 'Fix login', 1, 1, 'fix/login');
             INSERT INTO session_commit(source, session_id, repo_id, hash, confidence, weight, share)
                 VALUES ('claude_code', 's1', 1, 'abc', 'high', 1.0, 1.0);",
        )
        .unwrap();
        save_rule(
            &tx,
            &TagRule {
                id: None,
                tag_id: bug,
                kind: RuleKind::BranchPrefix,
                pattern: "fix/".into(),
            },
        )
        .unwrap();
        assert_eq!(session_tags(&tx, "claude_code", "s1").unwrap(), vec![bug]);
    }

    #[test]
    fn cost_per_tag_adds_up() {
        let mut db = db();
        let bug = bug(&db.conn);
        let tx = db.transaction().unwrap();
        tag_sessions(
            &tx,
            &[key("claude_code", "s1"), key("codex", "s3")],
            &[bug],
            &[],
        )
        .unwrap();
        tx.commit().unwrap();
        let cal = Calendar {
            today: 20_001,
            week_starts_monday: true,
        };
        let w = work_types(
            &db.conn,
            &Filters::default(),
            CostMode::Best,
            Granularity::Day,
            cal,
        )
        .unwrap();
        let row = |t: Option<i64>| w.rows.iter().find(|r| r.tag_id == t).unwrap().clone();
        // s1 = 0.5 + 1.0, s3 = 1.5 → 3.0 over two sessions; s2 is untagged.
        let b = row(Some(bug));
        assert_eq!(b.sessions, 2);
        assert!((b.cost - 3.0).abs() < 1e-9);
        assert!((b.avg_cost - 1.5).abs() < 1e-9);
        assert!((b.series.iter().sum::<f64>() - b.cost).abs() < 1e-9);
        assert_eq!(w.buckets, vec![20_000, 20_001]);
        let u = row(None);
        assert_eq!(u.sessions, 1);
        assert!((u.cost - 0.5).abs() < 1e-9);
        // The same number through the session list.
        let page = crate::query::sessions(
            &db.conn,
            &Filters {
                tags: vec![bug],
                ..Default::default()
            },
            CostMode::Best,
            &Default::default(),
        )
        .unwrap();
        let total: f64 = page.rows.iter().map(|r| r.cost).sum();
        assert!((total - b.cost).abs() < 1e-9);
    }
}
