//! GitHub Copilot: Copilot CLI `session-store.db` and VS Code Copilot Chat OpenTelemetry file
//! exports.
//!
// Ported from Tokscale crates/tokscale-core/src/sessions/{copilot_session_store,copilot}.rs (MIT):
// the session-store query, nano-AIU cost and the GenAI attribute names. The OTEL reader keeps
// chat spans and inference logs only and deduplicates them by response id (Tokscale additionally
// reconciles agent-turn logs and summary spans).

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{infer_provider, normalize_project, parse_jsonl, parse_whole, Source};
use crate::env::Env;
use crate::model::{FileCursor, ParseOutput, SourceId, Tokens, UsageEvent};
use crate::util::parse_ts;

pub const ID: SourceId = "copilot";
const NANO_AIU_PER_USD: f64 = 1e11;

pub struct Copilot;

impl Source for Copilot {
    fn id(&self) -> SourceId {
        ID
    }
    fn display_name(&self) -> &'static str {
        "GitHub Copilot"
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        let base = env.home.join(".copilot");
        let mut v = vec![base.join("session-store.db"), base.join("otel")];
        if let Some(p) = env
            .var("COPILOT_OTEL_FILE_EXPORTER_PATH")
            .filter(|_| !env.is_wsl)
        {
            v.push(crate::env::expand_tilde(env, p));
        }
        v
    }
    fn watch_globs(&self) -> Vec<String> {
        vec!["*.jsonl".into(), "session-store.db".into()]
    }
    fn subscription_billed(&self) -> bool {
        true
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        if path.extension().is_some_and(|e| e == "db") {
            parse_whole(path, prev, |out| parse_session_store(path, out))
        } else {
            parse_otel(path, prev)
        }
    }
}

fn preferred_model(usage_model: Option<String>, model: Option<String>) -> String {
    [usage_model, model]
        .into_iter()
        .flatten()
        .map(|m| m.trim().to_string())
        .find(|m| !m.is_empty())
        .unwrap_or_else(|| "auto".into())
}

/// Copilot CLI: `assistant_usage_events` (input is gross of cache).
fn parse_session_store(path: &Path, out: &mut ParseOutput) -> Result<()> {
    let db = crate::sqlite_ro::open(path)?;
    if !crate::sqlite_ro::has_table(&db, "assistant_usage_events") {
        out.warnings
            .push("no `assistant_usage_events` table".into());
        return Ok(());
    }
    let join = crate::sqlite_ro::has_table(&db, "sessions");
    let sql = format!(
        "SELECT e.id, e.session_id, e.model, e.copilot_usage_model, e.input_tokens, e.output_tokens,
                e.cache_read_tokens, e.cache_write_tokens, e.reasoning_tokens, e.total_nano_aiu, e.created_at,
                {}, {}
         FROM assistant_usage_events e {}",
        if join { "s.cwd" } else { "NULL" },
        if join { "s.created_at" } else { "NULL" },
        if join { "LEFT JOIN sessions s ON s.id = e.session_id" } else { "" }
    );
    let mut stmt = db.prepare(&sql)?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let session: String = r.get::<_, Option<String>>(1)?.unwrap_or_default();
        if session.trim().is_empty() {
            out.skipped.other += 1;
            continue;
        }
        let n = |i: usize| -> rusqlite::Result<i64> {
            Ok(r.get::<_, Option<i64>>(i)?.unwrap_or(0).max(0))
        };
        let (cr, cw) = (n(6)?, n(7)?);
        let tokens = Tokens {
            input: (n(4)? - cr - cw).max(0),
            output: n(5)?,
            reasoning: n(8)?,
            cache_read: cr,
            cache_write_5m: cw,
            cache_write_1h: 0,
        };
        let nano = n(9)?;
        if tokens.is_zero() && nano == 0 {
            out.skipped.zero_tokens += 1;
            continue;
        }
        let model = preferred_model(r.get(3)?, r.get(2)?);
        let ts = r
            .get::<_, Option<String>>(10)?
            .as_deref()
            .and_then(parse_ts)
            .or_else(|| {
                r.get::<_, Option<String>>(12)
                    .ok()
                    .flatten()
                    .as_deref()
                    .and_then(parse_ts)
            })
            .unwrap_or(0);
        let mut e = UsageEvent::new(ID, format!("copilot-cli:{session}:{id}"), &model, ts);
        e.session_id = Some(session);
        e.tokens = tokens;
        e.cost_reported = (nano > 0).then_some(nano as f64 / NANO_AIU_PER_USD);
        e.provider = infer_provider(&model).or_else(|| Some("github-copilot".into()));
        e.project_path = r
            .get::<_, Option<String>>(11)?
            .as_deref()
            .and_then(normalize_project);
        out.events.push(e);
    }
    Ok(())
}

#[derive(Default, Serialize, Deserialize)]
struct OtelState {
    saw_chat_span: bool,
}

fn attr_i64(a: &Map<String, Value>, keys: &[&str]) -> i64 {
    keys.iter()
        .find_map(|k| {
            a.get(*k).and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_f64().map(|f| f as i64))
                    .or_else(|| v.as_str()?.parse().ok())
            })
        })
        .unwrap_or(0)
        .max(0)
}

fn attr_str<'a>(a: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| {
        a.get(*k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    })
}

/// `[seconds, nanos]` hr-time arrays or scalar epochs (s / ms / µs / ns).
fn otel_ts(v: &Value) -> Option<i64> {
    let hr = |x: &Value| -> Option<i64> {
        let a = x.as_array()?;
        Some(a.first()?.as_i64()? * 1000 + a.get(1)?.as_i64()? / 1_000_000)
    };
    let scalar = |x: &Value| -> Option<i64> {
        let raw = x.as_i64().or_else(|| x.as_str()?.parse().ok())?;
        Some(match raw.abs() {
            100_000_000_000_000_000.. => raw / 1_000_000,
            100_000_000_000_000.. => raw / 1_000,
            100_000_000_000.. => raw,
            _ => raw * 1000,
        })
    };
    v.get("startTime")
        .and_then(hr)
        .or_else(|| v.get("hrTime").and_then(hr))
        .or_else(|| v.get("_hrTime").and_then(hr))
        .or_else(|| v.get("time").and_then(hr))
        .or_else(|| v.get("timestamp").and_then(scalar))
        .or_else(|| v.get("startTimeUnixNano").and_then(scalar))
        .or_else(|| v.get("timeUnixNano").and_then(scalar))
        .filter(|t| *t > 0)
}

fn parse_otel(path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
    let fallback_ts = crate::util::file_meta(path).map(|m| m.1).unwrap_or(0);
    parse_jsonl::<OtelState>(path, prev, |st, raw, out| {
        if !raw
            .windows(14)
            .any(|w| w == b"gen_ai.usage.i" || w == b"gen_ai.usage.o")
        {
            return;
        }
        let v: Value = match serde_json::from_slice(raw) {
            Ok(v) => v,
            Err(_) => {
                out.skipped.malformed += 1;
                return;
            }
        };
        let Some(a) = v.get("attributes").and_then(Value::as_object) else {
            return;
        };
        let is_chat = a.get("gen_ai.operation.name").and_then(Value::as_str) == Some("chat");
        let is_inference = a.get("event.name").and_then(Value::as_str)
            == Some("gen_ai.client.inference.operation.details");
        if !is_chat && !is_inference {
            // Agent-turn logs and invoke_agent spans aggregate the chat calls: skipped.
            return;
        }
        let input = attr_i64(a, &["gen_ai.usage.input_tokens"]);
        let cache_read = attr_i64(
            a,
            &[
                "gen_ai.usage.cache_read.input_tokens",
                "gen_ai.usage.cache_read_input_tokens",
            ],
        );
        let tokens = Tokens {
            input: input - cache_read.min(input),
            output: attr_i64(a, &["gen_ai.usage.output_tokens"]),
            reasoning: attr_i64(
                a,
                &[
                    "gen_ai.usage.reasoning.output_tokens",
                    "gen_ai.usage.reasoning_tokens",
                ],
            ),
            cache_read,
            cache_write_5m: attr_i64(
                a,
                &[
                    "gen_ai.usage.cache_write.input_tokens",
                    "gen_ai.usage.cache_creation.input_tokens",
                    "gen_ai.usage.cache_write_input_tokens",
                    "gen_ai.usage.cache_creation_input_tokens",
                ],
            ),
            cache_write_1h: 0,
        };
        if tokens.is_zero() {
            out.skipped.zero_tokens += 1;
            return;
        }
        let trace = v
            .get("traceId")
            .or_else(|| v.pointer("/spanContext/traceId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let span = v
            .get("spanId")
            .or_else(|| v.pointer("/spanContext/spanId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let key = match attr_str(a, &["gen_ai.response.id"]) {
            Some(id) => format!("copilot:resp:{id}"),
            None if is_chat => format!("copilot:span:{trace}:{span}"),
            // An inference log without a response id duplicates a chat span when spans exist.
            None if st.saw_chat_span => return,
            None => format!(
                "copilot:log:{}",
                super::short_hash(&[&String::from_utf8_lossy(raw)])
            ),
        };
        if is_chat {
            st.saw_chat_span = true;
        }
        let model =
            attr_str(a, &["gen_ai.response.model", "gen_ai.request.model"]).unwrap_or("auto");
        let session = attr_str(
            a,
            &[
                "gen_ai.conversation.id",
                "copilot_chat.session_id",
                "copilot_chat.chat_session_id",
            ],
        )
        .unwrap_or(trace)
        .to_string();
        let ts = otel_ts(&v).unwrap_or(fallback_ts);
        let mut e = UsageEvent::new(ID, key, model, ts);
        e.session_id = (!session.is_empty()).then_some(session);
        e.tokens = tokens;
        e.provider = infer_provider(model).or_else(|| Some("github-copilot".into()));
        e.is_subagent = attr_str(a, &["gen_ai.agent.id"])
            .is_some_and(|s| s != "GitHub Copilot Chat" && s != "copilot");
        out.events.push(e);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::test_util::fixture;

    #[test]
    fn session_store() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("session-store.db");
        let c = rusqlite::Connection::open(&p).unwrap();
        c.execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, cwd TEXT, created_at TEXT);
             CREATE TABLE assistant_usage_events (id INTEGER PRIMARY KEY, session_id TEXT, turn_index INTEGER,
                model TEXT, copilot_usage_model TEXT, input_tokens INTEGER, output_tokens INTEGER,
                cache_read_tokens INTEGER, cache_write_tokens INTEGER, reasoning_tokens INTEGER,
                total_nano_aiu INTEGER, duration_ms INTEGER, created_at TEXT);
             INSERT INTO sessions VALUES ('cs-1', '/home/demo/cp', '2025-01-10T09:00:00Z');
             INSERT INTO assistant_usage_events VALUES (1, 'cs-1', 0, 'claude-sonnet-4.5', '', 5000, 200,
                4000, 500, 30, 2500000000, 1200, '2025-01-10T09:00:05Z');",
        )
        .unwrap();
        drop(c);
        let out = Copilot.parse_file(&p, None).unwrap();
        assert_eq!(out.events.len(), 1);
        let e = &out.events[0];
        assert_eq!(
            e.tokens,
            Tokens {
                input: 500,
                output: 200,
                reasoning: 30,
                cache_read: 4000,
                cache_write_5m: 500,
                cache_write_1h: 0
            }
        );
        assert_eq!(e.model_raw, "claude-sonnet-4.5");
        assert_eq!(e.cost_reported, Some(0.025));
        assert_eq!(e.project_path.as_deref(), Some("/home/demo/cp"));
    }

    #[test]
    fn otel_chat_spans_and_logs_dedup() {
        let out = Copilot
            .parse_file(&fixture("copilot/otel/copilot-otel.jsonl"), None)
            .unwrap();
        // Span + matching inference log (same response id) → 1; second span → 1; agent turn ignored.
        assert_eq!(out.events.len(), 2, "{:?}", out.events);
        let e = out
            .events
            .iter()
            .find(|e| e.dedup_key == "copilot:resp:r-1")
            .unwrap();
        assert_eq!(
            e.tokens,
            Tokens {
                input: 200,
                output: 50,
                cache_read: 800,
                ..Default::default()
            }
        );
        assert_eq!(e.model_raw, "gpt-4o");
        assert_eq!(e.session_id.as_deref(), Some("conv-1"));
        assert_eq!(e.ts, 1_736_499_600_000);
    }
}
