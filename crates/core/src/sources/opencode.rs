//! OpenCode (SQLite `opencode*.db` + legacy JSON message files) and Kilo CLI (`kilo.db`, same
//! schema).
//!
// Ported from Tokscale crates/tokscale-core/src/sessions/{opencode,opencode_schema,kilo}.rs
// (MIT): v1 `message` and v2 `session_message` tables, dedup by message id, reported cost.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::Value;

use super::{infer_provider, normalize_project, parse_whole, Source};
use crate::env::Env;
use crate::model::{FileCursor, ParseOutput, SourceId, Tokens, UsageEvent};
use crate::sqlite_ro;
use crate::util::{json_f64, json_i64, json_str, json_ts};

pub struct OpenCode {
    id: SourceId,
    name: &'static str,
    dir: &'static str,
}

#[allow(clippy::self_named_constructors)]
impl OpenCode {
    pub const fn opencode() -> Self {
        Self {
            id: "opencode",
            name: "OpenCode",
            dir: "opencode",
        }
    }
    pub const fn kilo_cli() -> Self {
        Self {
            id: "kilo_cli",
            name: "Kilo CLI",
            dir: "kilo",
        }
    }
}

impl Source for OpenCode {
    fn id(&self) -> SourceId {
        self.id
    }
    fn display_name(&self) -> &'static str {
        self.name
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        // OpenCode uses XDG paths on every OS, Windows included.
        vec![env.xdg_data().join(self.dir)]
    }
    fn watch_globs(&self) -> Vec<String> {
        if self.dir == "kilo" {
            vec!["kilo.db".into()]
        } else {
            vec!["opencode*.db".into(), "storage/message/**/*.json".into()]
        }
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        let id = self.id;
        if path.extension().is_some_and(|e| e == "db") {
            parse_whole(path, prev, |out| parse_db(id, path, out))
        } else {
            parse_whole(path, prev, |out| parse_legacy_json(id, path, out))
        }
    }
}

/// Turn one assistant message JSON into an event. `row_id` / `session` / `dir` come from the row.
fn message_event(
    source: &str,
    v: &Value,
    row_id: Option<&str>,
    session: Option<&str>,
    dir: Option<&str>,
    fallback_ts: i64,
    out: &mut ParseOutput,
) {
    let Some(t) = v.get("tokens") else {
        out.skipped.no_usage += 1;
        return;
    };
    let n = |p: &str| json_i64(t.pointer(p)).unwrap_or(0).max(0);
    let tokens = Tokens {
        input: n("/input"),
        output: n("/output"),
        reasoning: n("/reasoning"),
        cache_read: n("/cache/read"),
        cache_write_5m: n("/cache/write"),
        cache_write_1h: 0,
    };
    let cost = json_f64(v.get("cost")).filter(|c| c.is_finite() && *c > 0.0);
    if tokens.is_zero() && cost.is_none() {
        out.skipped.zero_tokens += 1;
        return;
    }
    let model = json_str(v.get("modelID"))
        .or_else(|| json_str(v.pointer("/model/id")))
        .or_else(|| json_str(v.pointer("/model/modelID")))
        .unwrap_or("unknown");
    let provider =
        json_str(v.get("providerID")).or_else(|| json_str(v.pointer("/model/providerID")));
    let Some(id) = json_str(v.get("id")).or(row_id) else {
        out.skipped.other += 1;
        return;
    };
    let ts = json_ts(v.pointer("/time/created"))
        .or_else(|| json_ts(v.pointer("/time/completed")))
        .unwrap_or(fallback_ts);
    let mut e = UsageEvent::new(source, format!("{source}:{id}"), model, ts);
    e.session_id = json_str(v.get("sessionID")).or(session).map(str::to_string);
    e.tokens = tokens;
    e.cost_reported = cost;
    e.provider = provider
        .map(str::to_string)
        .or_else(|| infer_provider(model));
    e.project_path = json_str(v.pointer("/path/root"))
        .or_else(|| json_str(v.pointer("/path/cwd")))
        .or(dir)
        .and_then(normalize_project);
    out.events.push(e);
}

fn parse_db(source: &str, path: &Path, out: &mut ParseOutput) -> Result<()> {
    let db = sqlite_ro::open(path)?;
    let fallback_ts = crate::util::file_meta(path).map(|m| m.1).unwrap_or(0);
    let has_session = sqlite_ro::has_table(&db, "session")
        && sqlite_ro::columns(&db, "session")
            .iter()
            .any(|c| c == "directory");
    let join = if has_session {
        (
            "NULLIF(s.directory, '')",
            "LEFT JOIN session s ON s.id = m.session_id",
        )
    } else {
        ("NULL", "")
    };
    let mut queries = Vec::new();
    if sqlite_ro::has_table(&db, "session_message") {
        queries.push(format!(
            "SELECT m.id, m.session_id, m.data, {} FROM session_message m {} WHERE m.type = 'assistant'",
            join.0, join.1
        ));
    }
    if sqlite_ro::has_table(&db, "message") {
        queries.push(format!(
            "SELECT m.id, m.session_id, m.data, {} FROM message m {}
             WHERE json_extract(m.data, '$.role') = 'assistant'",
            join.0, join.1
        ));
    }
    if queries.is_empty() {
        out.warnings.push("no OpenCode message table".into());
    }
    for sql in queries {
        let mut stmt = db.prepare(&sql)?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let id: Option<String> = r.get(0).ok();
            let session: Option<String> = r.get(1).ok();
            let data: Option<String> = r.get(2)?;
            let dir: Option<String> = r.get(3).ok().flatten();
            let Some(v) = data.and_then(|d| serde_json::from_str::<Value>(&d).ok()) else {
                out.skipped.malformed += 1;
                continue;
            };
            message_event(
                source,
                &v,
                id.as_deref(),
                session.as_deref(),
                dir.as_deref(),
                fallback_ts,
                out,
            );
        }
    }
    Ok(())
}

/// Legacy `storage/message/<session>/<message>.json`.
fn parse_legacy_json(source: &str, path: &Path, out: &mut ParseOutput) -> Result<()> {
    let v: Value = match serde_json::from_slice(&std::fs::read(path)?) {
        Ok(v) => v,
        Err(_) => {
            out.skipped.malformed += 1;
            return Ok(());
        }
    };
    if json_str(v.get("role")) != Some("assistant") {
        return Ok(());
    }
    let session = path
        .parent()
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy().to_string());
    let stem = path.file_stem().map(|s| {
        format!(
            "{}/{}",
            session.clone().unwrap_or_default(),
            s.to_string_lossy()
        )
    });
    let fallback_ts = crate::util::file_meta(path).map(|m| m.1).unwrap_or(0);
    message_event(
        source,
        &v,
        stem.as_deref(),
        session.as_deref(),
        None,
        fallback_ts,
        out,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::test_util::fixture;

    fn msg(id: &str, session: &str, input: i64, cost: f64) -> String {
        format!(
            r#"{{"id":"{id}","sessionID":"{session}","role":"assistant","modelID":"claude-sonnet-4-5","providerID":"anthropic",
               "cost":{cost},"time":{{"created":1736499600000,"completed":1736499605000}},"path":{{"cwd":"/x","root":"/home/demo/oc"}},
               "tokens":{{"input":{input},"output":20,"reasoning":5,"cache":{{"read":300,"write":40}}}}}}"#
        )
    }

    #[test]
    fn sqlite_v1_and_v2_dedup_by_message_id() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("opencode.db");
        let c = rusqlite::Connection::open(&p).unwrap();
        c.execute_batch(
            "CREATE TABLE session (id TEXT PRIMARY KEY, directory TEXT);
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, data TEXT);
             CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT, data TEXT);
             INSERT INTO session VALUES ('ses_1', '/home/demo/oc');",
        )
        .unwrap();
        c.execute(
            "INSERT INTO message VALUES ('msg_1','ses_1',?1)",
            [msg("msg_1", "ses_1", 100, 0.01)],
        )
        .unwrap();
        c.execute(
            "INSERT INTO message VALUES ('msg_u','ses_1','{\"role\":\"user\"}')",
            [],
        )
        .unwrap();
        // A forked session replays msg_1 in v2.
        c.execute(
            "INSERT INTO session_message VALUES ('r1','ses_2','assistant',?1)",
            [msg("msg_1", "ses_1", 100, 0.01)],
        )
        .unwrap();
        c.execute(
            "INSERT INTO session_message VALUES ('r2','ses_2','assistant',?1)",
            [msg("msg_2", "ses_2", 7, 0.0)],
        )
        .unwrap();
        drop(c);
        let out = OpenCode::opencode().parse_file(&p, None).unwrap();
        assert_eq!(out.events.len(), 2, "{:?}", out.events);
        let e = out
            .events
            .iter()
            .find(|e| e.dedup_key == "opencode:msg_1")
            .unwrap();
        assert_eq!(
            e.tokens,
            Tokens {
                input: 100,
                output: 20,
                reasoning: 5,
                cache_read: 300,
                cache_write_5m: 40,
                cache_write_1h: 0
            }
        );
        assert_eq!(e.cost_reported, Some(0.01));
        assert_eq!(e.project_path.as_deref(), Some("/home/demo/oc"));
        assert_eq!(out.skipped.duplicate, 1);
    }

    #[test]
    fn legacy_json_shares_key_with_db() {
        let out = OpenCode::opencode()
            .parse_file(&fixture("opencode/storage/message/ses_1/msg_1.json"), None)
            .unwrap();
        assert_eq!(out.events.len(), 1);
        assert_eq!(out.events[0].dedup_key, "opencode:msg_1");
        assert_eq!(out.events[0].session_id.as_deref(), Some("ses_1"));
    }
}
