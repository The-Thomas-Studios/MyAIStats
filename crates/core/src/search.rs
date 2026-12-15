//! Global search (Ctrl+K): notes, projects and tags matching a query. Sessions are found by the
//! session full-text search (`query::sessions` with `search`); this adds what that list cannot
//! show: the note text that matched, projects by name or path, and tags with their use.

use anyhow::Result;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::query::CostMode;

/// A session note containing the query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteHit {
    pub source: String,
    pub session_id: String,
    pub project: Option<String>,
    pub start_ts: Option<i64>,
    /// Up to ~90 characters of the note around the first match.
    pub note: String,
}

/// A project whose name or path contains the query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProjectHit {
    pub project: String,
    pub path: Option<String>,
    pub sessions: i64,
    pub cost: f64,
    pub last_ts: i64,
}

/// A tag whose name contains the query (built-in tags also match their translated name in the
/// UI), with the number of sessions carrying it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TagHit {
    pub id: i64,
    pub name: String,
    pub builtin: bool,
    pub sessions: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SearchHits {
    pub notes: Vec<NoteHit>,
    pub projects: Vec<ProjectHit>,
    pub tags: Vec<TagHit>,
}

/// `%query%` for LIKE, with the wildcards in the query escaped (`\` is the escape character).
fn like(q: &str) -> String {
    let mut s = String::with_capacity(q.len() + 2);
    s.push('%');
    for c in q.chars() {
        if matches!(c, '%' | '_' | '\\') {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('%');
    s
}

/// The part of `text` around the first case-insensitive match of `q`, on character
/// boundaries, with `…` where it was cut.
pub fn snippet(text: &str, q: &str, width: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= width {
        return text;
    }
    let lower: Vec<char> = text.to_lowercase().chars().collect();
    let ql: Vec<char> = q.to_lowercase().chars().collect();
    // Lowercasing can change the length of a few characters; then just take the start.
    let at = if lower.len() == chars.len() && !ql.is_empty() {
        lower
            .windows(ql.len())
            .position(|w| w == ql.as_slice())
            .unwrap_or(0)
    } else {
        0
    };
    let start = at.saturating_sub(width / 3).min(chars.len() - width);
    let end = start + width;
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&chars[start..end]);
    if end < chars.len() {
        out.push('…');
    }
    out
}

/// Notes, projects and tags matching `q` (at least two characters), `limit` of each.
pub fn search(conn: &Connection, q: &str, mode: CostMode, limit: usize) -> Result<SearchHits> {
    let q = q.trim();
    if q.chars().count() < 2 {
        return Ok(SearchHits::default());
    }
    let pat = like(q);
    let lim = limit as i64;

    let mut st = conn.prepare(
        "SELECT n.source, n.session_id, s.project_name, s.start_ts, n.note FROM session_note n
         LEFT JOIN session s ON s.source = n.source AND s.session_id = n.session_id
         WHERE n.note LIKE ?1 ESCAPE '\\' ORDER BY n.updated_at DESC LIMIT ?2",
    )?;
    let notes = st
        .query_map(params![pat, lim], |r| {
            Ok(NoteHit {
                source: r.get(0)?,
                session_id: r.get(1)?,
                project: r.get(2)?,
                start_ts: r.get(3)?,
                note: snippet(&r.get::<_, String>(4)?, q, 90),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut st = conn.prepare(&format!(
        "SELECT project_name, max(project_path), count(*), sum(COALESCE({}, 0)), max(end_ts)
         FROM session WHERE project_name IS NOT NULL AND project_name <> ''
           AND (project_name LIKE ?1 ESCAPE '\\' OR project_path LIKE ?1 ESCAPE '\\')
         GROUP BY project_name
         ORDER BY (project_name LIKE ?1 ESCAPE '\\') DESC, max(end_ts) DESC LIMIT ?2",
        mode.col()
    ))?;
    let projects = st
        .query_map(params![pat, lim], |r| {
            Ok(ProjectHit {
                project: r.get(0)?,
                path: r.get(1)?,
                sessions: r.get(2)?,
                cost: r.get(3)?,
                last_ts: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut st = conn.prepare(
        "SELECT t.id, t.name, t.builtin, (SELECT count(*) FROM session_tag st WHERE st.tag_id = t.id)
         FROM tag t WHERE t.name LIKE ?1 ESCAPE '\\' ORDER BY 4 DESC, t.name LIMIT ?2",
    )?;
    let tags = st
        .query_map(params![pat, lim], |r| {
            Ok(TagHit {
                id: r.get(0)?,
                name: r.get(1)?,
                builtin: r.get::<_, i64>(2)? != 0,
                sessions: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(SearchHits {
        notes,
        projects,
        tags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Tokens, UsageEvent};
    use crate::testutil;

    fn ev(session: &str, key: &str, path: &str, ts: i64) -> UsageEvent {
        let mut e = UsageEvent::new("claude_code", key, "claude-sonnet-4-5", ts);
        e.session_id = Some(session.into());
        e.project_path = Some(path.into());
        e.cost_reported = Some(1.0);
        e.tokens = Tokens {
            input: 10,
            ..Default::default()
        };
        e
    }

    #[test]
    fn finds_notes_projects_and_tags() {
        let t0 = 1_765_000_000_000;
        let db = testutil::db_with(
            &[
                ev("s1", "k1", "/home/demo/work/atlas-api", t0),
                ev("s2", "k2", "/home/demo/work/atlas-api", t0 + 3_600_000),
                ev("s3", "k3", "/home/demo/side/tinyparse", t0 + 7_200_000),
            ],
            "UTC",
        );
        let c = &db.conn;
        c.execute_batch(
            "INSERT INTO session_note(source, session_id, note, updated_at) VALUES
               ('claude_code', 's1', 'Fixed the request router timeout after a long hunt', 1),
               ('claude_code', 's3', 'Parser rewrite, 100% done', 2);
             INSERT INTO tag(name) VALUES ('router-work');
             INSERT INTO session_tag(source, session_id, tag_id)
               SELECT 'claude_code', 's1', id FROM tag WHERE name = 'router-work';",
        )
        .unwrap();

        let h = search(c, "router", CostMode::Reported, 10).unwrap();
        assert_eq!(h.notes.len(), 1);
        assert_eq!(h.notes[0].session_id, "s1");
        assert_eq!(h.notes[0].project.as_deref(), Some("atlas-api"));
        assert!(h.notes[0].note.contains("request router"));
        assert_eq!(h.tags.len(), 1);
        assert_eq!(
            (h.tags[0].name.as_str(), h.tags[0].sessions),
            ("router-work", 1)
        );
        assert!(h.projects.is_empty());

        // Projects by name or by a folder in their path, with sessions and cost.
        let h = search(c, "atlas", CostMode::Reported, 10).unwrap();
        assert_eq!(h.projects.len(), 1);
        assert_eq!(h.projects[0].project, "atlas-api");
        assert_eq!(h.projects[0].sessions, 2);
        assert!((h.projects[0].cost - 2.0).abs() < 1e-9);
        let h = search(c, "/side/", CostMode::Reported, 10).unwrap();
        assert_eq!(h.projects[0].project, "tinyparse");

        // LIKE wildcards in the query are plain characters.
        assert_eq!(
            search(c, "100%", CostMode::Reported, 10)
                .unwrap()
                .notes
                .len(),
            1
        );
        assert!(search(c, "1_0", CostMode::Reported, 10)
            .unwrap()
            .notes
            .is_empty());
        // Built-in tags are found by their stored name; one letter finds nothing.
        assert_eq!(
            search(c, "bug", CostMode::Reported, 10).unwrap().tags[0].name,
            "bug"
        );
        assert_eq!(
            search(c, "a", CostMode::Reported, 10).unwrap(),
            SearchHits::default()
        );
    }

    #[test]
    fn snippets_cut_around_the_match() {
        let long = "word ".repeat(40) + "needle here " + &"tail ".repeat(40);
        let s = snippet(&long, "NEEDLE", 40);
        assert!(s.starts_with('…') && s.ends_with('…'), "{s}");
        assert!(s.contains("needle"), "{s}");
        assert_eq!(s.chars().filter(|c| *c != '…').count(), 40);
        assert_eq!(snippet("short  note\nhere", "x", 40), "short note here");
    }
}
