//! Local models (Ollama, LM Studio): an opt-in recording proxy on 127.0.0.1.
//!
//! Neither tool writes token logs, so the app can sit between a coding tool and the local model
//! server: the tool talks to the proxy port, the proxy forwards every request unchanged to the
//! model server and reads the numbers from the answer as it streams back (model id, token
//! counts, time to the first and last byte). Prompts and answers pass through untouched and are
//! never stored: only the numbers are kept, in memory until the next tick, then as usage events.
//!
//! A local request costs nothing; the API-equivalent cost is what the same tokens would cost on a
//! similar cloud model (see [`equivalent`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use rusqlite::{params, params_from_iter, Connection, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::model::{Timing, Tokens, UsageEvent};
use crate::pricing::{Price, PriceBook};
use crate::query::Filters;
use crate::settings::AppSettings;

mod proxy;
pub use proxy::Proxy;

pub const OLLAMA: &str = "ollama";
pub const LMSTUDIO: &str = "lmstudio";
/// Sources recorded by the proxy.
pub const SOURCES: [&str; 2] = [OLLAMA, LMSTUDIO];
/// Requests further apart than this start a new session.
pub const SESSION_GAP_MS: i64 = 30 * 60_000;
/// Suffix of the event key of a request whose output was estimated from the number of streamed
/// parts (the server sent no token counts).
pub const ESTIMATED_SUFFIX: &str = ":e";

pub fn is_local(source: &str) -> bool {
    SOURCES.contains(&source)
}

/// One proxy: where it listens (always 127.0.0.1) and the model server it forwards to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub source: &'static str,
    pub port: u16,
    pub upstream: String,
}

/// The proxies the settings turn on.
pub fn endpoints(s: &AppSettings) -> Vec<Endpoint> {
    let mut out = Vec::new();
    if s.local_ollama {
        out.push(Endpoint {
            source: OLLAMA,
            port: s.local_ollama_port,
            upstream: s
                .local_ollama_upstream
                .trim()
                .trim_end_matches('/')
                .to_string(),
        });
    }
    if s.local_lmstudio {
        out.push(Endpoint {
            source: LMSTUDIO,
            port: s.local_lmstudio_port,
            upstream: s
                .local_lmstudio_upstream
                .trim()
                .trim_end_matches('/')
                .to_string(),
        });
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Reading the numbers from an answer.

/// What one answer said about its size. Numbers and the model id only.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Measured {
    pub model: Option<String>,
    pub tokens: Tokens,
    /// No token counts in the answer: output estimated from the number of streamed parts.
    pub estimated: bool,
}

/// Largest body kept whole to read a non-streamed answer.
const MAX_WHOLE: usize = 32 << 20;
/// Longest line of a streamed answer that is still read.
const MAX_LINE: usize = 4 << 20;

/// Reads token counts from an answer as it streams through: Ollama's native API (the final
/// `done` object), OpenAI-compatible APIs (`usage`, also in server-sent events), the Responses
/// and Anthropic-style APIs and LM Studio's own `stats`. Text fields are never looked at.
#[derive(Debug, Default)]
pub struct Meter {
    line: Vec<u8>,
    whole: Option<Vec<u8>>,
    parsed: usize,
    model: Option<String>,
    input: i64,
    output: i64,
    cached: i64,
    cache_extra: i64,
    reasoning: i64,
    has_usage: bool,
    parts: i64,
}

fn num(v: &Value, k: &str) -> Option<i64> {
    v.get(k).and_then(Value::as_i64).filter(|n| *n >= 0)
}

impl Meter {
    /// `content_type` of the answer: a JSON body is also kept whole (up to 32 MB) in case it is
    /// spread over several lines.
    pub fn new(content_type: &str) -> Self {
        let ct = content_type.to_ascii_lowercase();
        let streamed = ct.contains("event-stream") || ct.contains("ndjson");
        Self {
            whole: (!streamed).then(Vec::new),
            ..Default::default()
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        if let Some(w) = &mut self.whole {
            if w.len() + bytes.len() <= MAX_WHOLE {
                w.extend_from_slice(bytes);
            } else {
                self.whole = None;
            }
        }
        let mut rest = bytes;
        while let Some(i) = memchr::memchr(b'\n', rest) {
            if self.line.len() + i <= MAX_LINE {
                self.line.extend_from_slice(&rest[..i]);
                let line = std::mem::take(&mut self.line);
                self.line_done(&line);
            } else {
                self.line.clear();
            }
            rest = &rest[i + 1..];
        }
        if self.line.len() + rest.len() <= MAX_LINE {
            self.line.extend_from_slice(rest);
        } else {
            self.line.clear();
        }
    }

    fn line_done(&mut self, line: &[u8]) {
        let mut l = line.trim_ascii();
        if let Some(d) = l.strip_prefix(b"data:") {
            l = d.trim_ascii();
        }
        if l.first() != Some(&b'{') {
            return;
        }
        if let Ok(v) = serde_json::from_slice::<Value>(l) {
            self.parsed += 1;
            self.absorb(&v);
        }
    }

    fn absorb(&mut self, v: &Value) {
        if self.model.is_none() {
            for m in [
                v.get("model"),
                v.pointer("/response/model"),
                v.pointer("/message/model"),
            ]
            .into_iter()
            .flatten()
            {
                if let Some(s) = m.as_str().filter(|s| !s.is_empty() && s.len() <= 200) {
                    self.model = Some(s.to_string());
                    break;
                }
            }
        }
        // Ollama native API: counts in the final object.
        if let Some(n) = num(v, "prompt_eval_count") {
            self.input = self.input.max(n);
            self.has_usage = true;
        }
        if let Some(n) = num(v, "eval_count") {
            self.output = self.output.max(n);
            self.has_usage = true;
        }
        if v.get("done") == Some(&Value::Bool(false)) {
            self.parts += 1;
        }
        // OpenAI chat/completions/embeddings, Responses API, Anthropic messages.
        for u in [
            v.get("usage"),
            v.pointer("/response/usage"),
            v.pointer("/message/usage"),
        ]
        .into_iter()
        .flatten()
        .filter(|u| u.is_object())
        {
            if let Some(n) = num(u, "prompt_tokens").or_else(|| num(u, "input_tokens")) {
                self.input = self.input.max(n);
                self.has_usage = true;
            }
            if let Some(n) = num(u, "completion_tokens").or_else(|| num(u, "output_tokens")) {
                self.output = self.output.max(n);
                self.has_usage = true;
            }
            for p in [
                "/prompt_tokens_details/cached_tokens",
                "/input_tokens_details/cached_tokens",
            ] {
                if let Some(n) = u.pointer(p).and_then(Value::as_i64).filter(|n| *n >= 0) {
                    self.cached = self.cached.max(n);
                }
            }
            if let Some(n) = num(u, "cache_read_input_tokens") {
                self.cache_extra = self.cache_extra.max(n);
            }
            for p in [
                "/completion_tokens_details/reasoning_tokens",
                "/output_tokens_details/reasoning_tokens",
            ] {
                if let Some(n) = u.pointer(p).and_then(Value::as_i64).filter(|n| *n >= 0) {
                    self.reasoning = self.reasoning.max(n);
                }
            }
        }
        // LM Studio's own REST API.
        if let Some(s) = v.get("stats").filter(|s| s.is_object()) {
            if let Some(n) = num(s, "input_tokens").or_else(|| num(s, "prompt_tokens")) {
                self.input = self.input.max(n);
                self.has_usage = true;
            }
            if let Some(n) = num(s, "total_output_tokens").or_else(|| num(s, "output_tokens")) {
                self.output = self.output.max(n);
                self.has_usage = true;
            }
            if let Some(n) = num(s, "reasoning_output_tokens") {
                self.reasoning = self.reasoning.max(n);
            }
        }
        // Streamed parts of an answer (counted for the estimate only).
        if v.get("choices")
            .and_then(Value::as_array)
            .is_some_and(|c| c.iter().any(|c| c.get("delta").is_some()))
            || v.get("type")
                .and_then(Value::as_str)
                .is_some_and(|t| t == "content_block_delta" || t == "response.output_text.delta")
        {
            self.parts += 1;
        }
    }

    /// The numbers, or `None` when the answer had none (a model list, an error, a download).
    pub fn finish(mut self) -> Option<Measured> {
        let line = std::mem::take(&mut self.line);
        self.line_done(&line);
        if self.parsed <= 1 {
            // A JSON answer spread over several lines.
            if let Some(v) = self
                .whole
                .take()
                .and_then(|w| serde_json::from_slice::<Value>(&w).ok())
            {
                self.absorb(&v);
            }
        }
        let mut t = Tokens::default();
        let estimated = if self.has_usage {
            let cached = self.cached.min(self.input);
            t.input = self.input - cached;
            t.cache_read = cached + self.cache_extra;
            let reasoning = self.reasoning.min(self.output);
            t.output = self.output - reasoning;
            t.reasoning = reasoning;
            false
        } else if self.parts > 0 {
            t.output = self.parts;
            true
        } else {
            return None;
        };
        if t.total() == 0 {
            return None;
        }
        Some(Measured {
            model: self.model,
            tokens: t,
            estimated,
        })
    }
}

/// The `model` field of a request body (the only field read from it).
pub fn request_model(body: &[u8]) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Only {
        model: Option<String>,
    }
    serde_json::from_slice::<Only>(body)
        .ok()?
        .model
        .filter(|m| !m.is_empty() && m.len() <= 200)
}

// ---------------------------------------------------------------------------------------------
// Cloud equivalent.

const NOISE: &[&str] = &[
    "instruct",
    "it",
    "chat",
    "latest",
    "gguf",
    "ggml",
    "mlx",
    "awq",
    "gptq",
    "exl2",
    "fp16",
    "bf16",
    "f16",
    "f32",
    "fp8",
    "int4",
    "int8",
    "4bit",
    "8bit",
    "3bit",
    "5bit",
    "6bit",
    "qat",
    "hf",
    "community",
    "lmstudio",
    "meta",
    "turbo",
    "versatile",
    "instant",
    "free",
    "base",
];

fn is_size(p: &str) -> Option<f64> {
    let n = p.strip_suffix('b')?;
    if n.is_empty() || !n.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    n.parse::<f64>().ok().filter(|v| *v > 0.0)
}

fn is_noise(p: &str) -> bool {
    NOISE.contains(&p)
        || (p.starts_with('q') || p.starts_with("iq"))
            && p[1..].starts_with(|c: char| c.is_ascii_digit())
        || p.strip_prefix('a').and_then(is_size).is_some()
        || p.strip_prefix('e').and_then(is_size).is_some()
}

/// Split `llama3.1` into `llama` and `3.1`, keep `8b` whole.
fn split_alnum(p: &str, out: &mut Vec<String>) {
    if is_size(p).is_some() {
        out.push(p.to_string());
        return;
    }
    let mut cur = String::new();
    let mut digit = None;
    for c in p.chars() {
        let d = c.is_ascii_digit() || (c == '.' && digit == Some(true));
        if digit.is_some_and(|was| was != d) && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        digit = Some(d);
        cur.push(c);
    }
    let cur = cur.trim_end_matches('.');
    if !cur.is_empty() {
        out.push(cur.to_string());
    }
}

fn segment_tokens(seg: &str, out: &mut Vec<String>) {
    for p in seg.split(['-', '_', ' ', ':', '@']) {
        if p.is_empty() || is_noise(p) {
            continue;
        }
        split_alnum(p, out);
    }
}

/// Name tokens and the size in billions of parameters of a local model id: `qwen2.5-coder:7b`
/// → `[qwen, 2.5, coder, 7b]`, 7; `lmstudio-community/Meta-Llama-3.1-8B-Instruct-GGUF` →
/// `[llama, 3.1, 8b]`, 8. The Ollama tag adds only the size; the publisher before `/` is dropped.
pub fn name_parts(model: &str) -> (Vec<String>, Option<f64>) {
    let m = model.trim().to_ascii_lowercase();
    let last = m.rsplit('/').next().unwrap_or(&m);
    let (name, tag) = match last.split_once(':') {
        Some((n, t)) => (n, t),
        None => (last, ""),
    };
    let mut tokens = Vec::new();
    segment_tokens(name, &mut tokens);
    let mut size = tokens.iter().find_map(|t| is_size(t));
    if size.is_none() {
        if let Some((t, v)) = tag
            .split(['-', '_'])
            .find_map(|p| is_size(p).map(|v| (p, v)))
        {
            tokens.push(t.to_string());
            size = Some(v);
        }
    }
    tokens.dedup();
    (tokens, size)
}

fn key_tokens(key: &str) -> Vec<String> {
    let mut out = Vec::new();
    for seg in key.split('/') {
        segment_tokens(seg, &mut out);
    }
    out
}

/// Cloud model priced in place of a local one, by size when no host sells the same model.
fn by_size(model: &str, size: Option<f64>) -> &'static str {
    if model.contains("embed") {
        return "text-embedding-3-small";
    }
    match size {
        Some(s) if s <= 10.0 => "gpt-4.1-nano",
        Some(s) if s <= 40.0 => "gpt-4.1-mini",
        Some(_) => "gpt-4.1",
        None => "gpt-4.1-mini",
    }
}

/// The price-list key a local model is priced as: the same open-weights model sold by a cloud
/// host (the median price when several sell it), otherwise an OpenAI model of similar size
/// (up to 10B → gpt-4.1-nano, up to 40B → gpt-4.1-mini, larger → gpt-4.1, unknown size →
/// gpt-4.1-mini; embedding models → text-embedding-3-small).
pub fn equivalent<'a>(
    model: &str,
    priced: impl Iterator<Item = (&'a String, &'a Price)>,
) -> String {
    let (tokens, size) = name_parts(model);
    let family = tokens
        .iter()
        .any(|t| t.len() >= 3 && t.chars().all(|c| c.is_ascii_alphabetic()));
    if family {
        let mut found: Vec<(f64, &String)> = priced
            .filter(|(_, p)| p.input + p.output > 0.0)
            .filter(|(k, _)| {
                let kt = key_tokens(k);
                tokens.iter().all(|t| kt.contains(t))
            })
            .map(|(k, p)| (p.input + p.output, k))
            .collect();
        if !found.is_empty() {
            found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
            return found[(found.len() - 1) / 2].1.clone();
        }
    }
    by_size(&model.to_ascii_lowercase(), size).to_string()
}

// ---------------------------------------------------------------------------------------------
// Recording.

/// One finished request, kept in memory until the next tick stores it.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub source: &'static str,
    pub model: String,
    /// When the request was sent to the model server (UTC ms).
    pub ts: i64,
    pub tokens: Tokens,
    pub estimated: bool,
    /// Time to the first and to the last byte of the answer (ms).
    pub first_ms: i64,
    pub last_ms: i64,
}

/// State of one proxy, shown in Settings.
#[derive(Debug, Clone, PartialEq, Serialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProxyStatus {
    pub source: String,
    pub enabled: bool,
    /// Address to point the coding tool at, e.g. `http://127.0.0.1:11435`.
    pub listen: String,
    pub upstream: String,
    pub running: bool,
    /// Why it could not start (e.g. the port is taken).
    #[ts(optional)]
    pub error: Option<String>,
    /// Requests recorded since the app started.
    pub requests: u64,
    #[ts(optional)]
    pub last_at: Option<i64>,
    /// Requests the model server could not be reached for.
    pub failed: u64,
}

/// Where proxies put what they measured.
#[derive(Debug, Default)]
pub struct Sink {
    records: Mutex<Vec<Record>>,
    counts: Mutex<HashMap<&'static str, (u64, i64, u64)>>,
    seq: AtomicU64,
}

impl Sink {
    pub fn push(&self, r: Record) {
        if let Ok(mut c) = self.counts.lock() {
            let e = c.entry(r.source).or_default();
            e.0 += 1;
            e.1 = e.1.max(r.ts);
        }
        if let Ok(mut v) = self.records.lock() {
            if v.len() < 100_000 {
                v.push(r);
            }
        }
    }
    pub fn failed(&self, source: &'static str) {
        if let Ok(mut c) = self.counts.lock() {
            c.entry(source).or_default().2 += 1;
        }
    }
    pub fn take(&self) -> Vec<Record> {
        self.records
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }
    fn counts(&self, source: &str) -> (u64, i64, u64) {
        self.counts
            .lock()
            .ok()
            .and_then(|c| c.get(source).copied())
            .unwrap_or_default()
    }
    fn next(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }
}

/// The running proxies, started and stopped to match the settings.
#[derive(Default)]
pub struct Runner {
    pub sink: Arc<Sink>,
    running: Vec<(Endpoint, Result<Proxy, String>)>,
}

impl Runner {
    /// Start what the settings turn on, stop the rest. A proxy that failed to start is tried
    /// again when its settings change.
    pub fn sync(&mut self, wanted: &[Endpoint]) {
        self.running.retain(|(ep, _)| wanted.contains(ep));
        for ep in wanted {
            if self.running.iter().any(|(e, _)| e == ep) {
                continue;
            }
            let p = Proxy::start(ep.clone(), self.sink.clone()).map_err(|e| format!("{e:#}"));
            if let Err(e) = &p {
                tracing::warn!("{} proxy: {e}", ep.source);
            }
            self.running.push((ep.clone(), p));
        }
    }

    pub fn status(&self, s: &AppSettings) -> Vec<ProxyStatus> {
        let conf = [
            (
                OLLAMA,
                s.local_ollama,
                s.local_ollama_port,
                &s.local_ollama_upstream,
            ),
            (
                LMSTUDIO,
                s.local_lmstudio,
                s.local_lmstudio_port,
                &s.local_lmstudio_upstream,
            ),
        ];
        conf.into_iter()
            .map(|(source, enabled, port, upstream)| {
                let run = self.running.iter().find(|(e, _)| e.source == source);
                let (requests, last, failed) = self.sink.counts(source);
                ProxyStatus {
                    source: source.into(),
                    enabled,
                    listen: format!("http://127.0.0.1:{port}"),
                    upstream: upstream.clone(),
                    running: run.is_some_and(|(_, p)| p.is_ok()),
                    error: run.and_then(|(_, p)| p.as_ref().err().cloned()),
                    requests,
                    last_at: (last > 0).then_some(last),
                    failed,
                }
            })
            .collect()
    }
}

/// Turn records into usage events (one session per burst of requests with less than 30 minutes
/// between them, continuing the last stored session of the tool) and their answer timings.
pub fn events(
    tx: &Transaction,
    records: &mut [Record],
    sink: &Sink,
) -> Result<(Vec<UsageEvent>, Vec<Timing>)> {
    records.sort_by_key(|r| r.ts);
    let mut last: HashMap<&'static str, (i64, String)> = HashMap::new();
    let mut events = Vec::with_capacity(records.len());
    let mut timings = Vec::with_capacity(records.len());
    for r in records.iter() {
        if !last.contains_key(r.source) {
            let prev: Option<(i64, String)> = tx
                .query_row(
                    "SELECT ts, session_id FROM usage_event WHERE source = ?1 AND session_id IS NOT NULL
                     ORDER BY ts DESC LIMIT 1",
                    [r.source],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .ok();
            if let Some(p) = prev {
                last.insert(r.source, p);
            }
        }
        let sid = match last.get(r.source) {
            Some((ts, sid)) if r.ts - ts < SESSION_GAP_MS && r.ts >= *ts - SESSION_GAP_MS => {
                sid.clone()
            }
            _ => format!("{}-{}", r.source, r.ts),
        };
        last.insert(
            r.source,
            (r.ts.max(last.get(r.source).map_or(0, |p| p.0)), sid.clone()),
        );
        let key = format!(
            "{}:{}:{}{}",
            r.source,
            r.ts,
            sink.next(),
            if r.estimated { ESTIMATED_SUFFIX } else { "" }
        );
        let mut ev = UsageEvent::new(r.source, key.clone(), r.model.clone(), r.ts);
        ev.session_id = Some(sid);
        ev.tokens = r.tokens;
        ev.cost_reported = Some(0.0);
        events.push(ev);
        timings.push(Timing {
            event_key: key,
            first_ms: r.first_ms,
            last_ms: r.last_ms,
        });
    }
    Ok((events, timings))
}

/// Store answer timings of local requests.
pub fn store_timings(tx: &Transaction, timings: &[Timing]) -> Result<()> {
    let mut st = tx.prepare_cached(
        "INSERT OR REPLACE INTO request_timing(event_key, first_ms, last_ms) VALUES (?1, ?2, ?3)",
    )?;
    for t in timings {
        st.execute(params![t.event_key, t.first_ms, t.last_ms])?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Query.

/// One local model over the filtered range.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LocalModel {
    pub source: String,
    pub model: String,
    pub requests: i64,
    /// Requests whose output was estimated (the server sent no counts).
    pub estimated: i64,
    pub input: i64,
    pub output: i64,
    pub tokens: i64,
    /// Time the model spent answering (sum of first to last byte, ms).
    pub busy_ms: i64,
    /// Median time to the first byte (ms).
    #[ts(optional)]
    pub first_ms: Option<i64>,
    /// Output tokens per second while answering.
    #[ts(optional)]
    pub tokens_per_sec: Option<f64>,
    /// Cloud model it is priced as.
    pub equivalent: String,
    /// What the same tokens would cost there (USD).
    pub cloud_cost: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LocalModels {
    pub models: Vec<LocalModel>,
    pub requests: i64,
    pub tokens: i64,
    pub busy_ms: i64,
    pub cloud_cost: f64,
    /// Whether any local model was ever recorded (outside the filters too).
    pub ever: bool,
}

pub fn models(conn: &Connection, f: &Filters, book: &PriceBook) -> Result<LocalModels> {
    let w = crate::query::event_where_as(f, "e");
    let and = if w.sql.trim().is_empty() {
        "WHERE"
    } else {
        "AND"
    };
    let sql = format!(
        "SELECT e.source, e.model_raw, e.dedup_key, e.input + e.cache_read + e.cache_write_5m + e.cache_write_1h,
                e.output + e.reasoning, COALESCE(e.cost_api, 0), t.first_ms, t.last_ms
         FROM usage_event e LEFT JOIN request_timing t ON t.event_key = e.dedup_key
         {} {and} e.source IN ('{OLLAMA}', '{LMSTUDIO}')",
        w.sql
    );
    struct Acc {
        m: LocalModel,
        firsts: Vec<i64>,
        gen_ms: i64,
        gen_out: i64,
    }
    let mut by: HashMap<(String, String), Acc> = HashMap::new();
    let mut st = conn.prepare(&sql)?;
    let mut q = st.query(params_from_iter(w.params.iter()))?;
    while let Some(r) = q.next()? {
        let (source, model): (String, String) = (r.get(0)?, r.get(1)?);
        let key: String = r.get(2)?;
        let (input, output, cost): (i64, i64, f64) = (r.get(3)?, r.get(4)?, r.get(5)?);
        let (first, last): (Option<i64>, Option<i64>) = (r.get(6)?, r.get(7)?);
        let a = by
            .entry((source.clone(), model.clone()))
            .or_insert_with(|| Acc {
                m: LocalModel {
                    equivalent: book.local_equivalent(&model),
                    source,
                    model,
                    requests: 0,
                    estimated: 0,
                    input: 0,
                    output: 0,
                    tokens: 0,
                    busy_ms: 0,
                    first_ms: None,
                    tokens_per_sec: None,
                    cloud_cost: 0.0,
                },
                firsts: Vec::new(),
                gen_ms: 0,
                gen_out: 0,
            });
        a.m.requests += 1;
        a.m.estimated += i64::from(key.ends_with(ESTIMATED_SUFFIX));
        a.m.input += input;
        a.m.output += output;
        a.m.tokens += input + output;
        a.m.cloud_cost += cost;
        if let (Some(f), Some(l)) = (first, last) {
            if (0..=l).contains(&f) && l <= crate::agents::MAX_ANSWER_MS {
                a.m.busy_ms += l;
                a.firsts.push(f);
                if l > f && output > 1 {
                    a.gen_ms += l - f;
                    a.gen_out += output;
                }
            }
        }
    }
    let mut out = LocalModels::default();
    for (_, mut a) in by {
        a.firsts.sort_unstable();
        a.m.first_ms = a.firsts.get(a.firsts.len() / 2).copied();
        a.m.tokens_per_sec =
            (a.gen_ms >= 200).then_some(a.gen_out as f64 * 1000.0 / a.gen_ms as f64);
        out.requests += a.m.requests;
        out.tokens += a.m.tokens;
        out.busy_ms += a.m.busy_ms;
        out.cloud_cost += a.m.cloud_cost;
        out.models.push(a.m);
    }
    out.models
        .sort_by(|a, b| b.tokens.cmp(&a.tokens).then(a.model.cmp(&b.model)));
    out.ever = !out.models.is_empty()
        || conn
            .query_row(
                &format!(
                    "SELECT EXISTS(SELECT 1 FROM usage_event WHERE source IN ('{OLLAMA}', '{LMSTUDIO}'))"
                ),
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
    Ok(out)
}

#[cfg(test)]
mod tests;
