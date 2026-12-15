//! Example plugin: one JSON object per line with the generic import's column names, e.g.
//! `{"timestamp":"2026-03-18T09:30:00Z","model":"gpt-5","input_tokens":1200,"output_tokens":300}`.
//! Optional: `reasoning_tokens`, `cache_read_tokens`, `cache_write_tokens`, `cost_usd`,
//! `session_id`, `project`, `id`.

use myaistats_plugin_sdk::*;
use serde_json::Value;

struct Jsonl;

impl Plugin for Jsonl {
    fn describe() -> PluginInfo {
        PluginInfo::new("jsonl-usage", "JSONL usage", "0.1.0", &["**/*.jsonl"])
    }

    fn parse(bytes: Vec<u8>, state: Vec<u8>) -> Result<ParseResult, String> {
        Ok(lines(&bytes, state, |line| {
            let v: Value = serde_json::from_slice(line).ok()?;
            let num = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
            let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
            let ts = match v.get("timestamp")? {
                Value::Number(n) => parse_timestamp(&n.to_string())?,
                t => parse_timestamp(t.as_str()?)?,
            };
            let id = text("id").unwrap_or_else(|| hash_id(line));
            let mut e = UsageEvent::new(id, ts, text("model").unwrap_or_else(|| "unknown".into()));
            (e.input, e.output, e.reasoning) = (
                num("input_tokens"),
                num("output_tokens"),
                num("reasoning_tokens"),
            );
            (e.cache_read, e.cache_write_5m) =
                (num("cache_read_tokens"), num("cache_write_tokens"));
            e.cost_usd = v.get("cost_usd").and_then(Value::as_f64);
            (e.session_id, e.project_path) = (text("session_id"), text("project"));
            Some(e)
        }))
    }
}

export_plugin!(Jsonl);
