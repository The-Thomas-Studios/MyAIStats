//! What agents do: tool calls by kind, loops of repeated calls, files read again and again,
//! API errors and response times. Parsers fill [`crate::model::Activity`]; nothing here ever
//! sees tool inputs, outputs or message text, only names, kinds, file paths of reads and edits,
//! sizes and hashes.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{params, params_from_iter, Connection, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::model::Activity;
use crate::query::{CostMode, Filters, Where};

// --------------------------------------------------------------------------- classification

/// Action kinds, in display order.
pub const KINDS: [&str; 9] = [
    "read", "edit", "command", "search", "web", "agent", "mcp", "other", "reply",
];

/// The kind of action a tool name stands for.
pub fn action_kind(name: &str) -> &'static str {
    if name.starts_with("mcp__") {
        return "mcp";
    }
    match name {
        "Read" | "NotebookRead" | "read_file" | "view_image" | "ReadFile" | "read_many_files" => {
            "read"
        }
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" | "apply_patch" | "write_file"
        | "replace" | "edit_file" => "edit",
        "Bash" | "BashOutput" | "KillShell" | "KillBash" | "shell" | "local_shell"
        | "exec_command" | "write_stdin" | "run_shell_command" | "unified_exec" => "command",
        "Grep"
        | "Glob"
        | "LS"
        | "grep_files"
        | "list_dir"
        | "glob"
        | "search_file_content"
        | "list_directory"
        | "ToolSearch" => "search",
        "WebFetch" | "WebSearch" | "web_search" | "web_fetch" | "google_web_search" => "web",
        "Task" | "Agent" | "spawn_agent" => "agent",
        _ => "other",
    }
}

/// The file a read or an edit works on (its path only).
pub fn target_path(kind: &str, input: &Value) -> Option<String> {
    if kind != "read" && kind != "edit" {
        return None;
    }
    ["file_path", "notebook_path", "path", "absolute_path"]
        .iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str))
        .filter(|p| !p.trim().is_empty() && p.len() < 1024)
        .map(|p| p.replace('\\', "/"))
}

/// Short hash of a call's input, to tell identical calls apart from different ones.
pub fn input_hash(name: &str, raw_input: &[u8]) -> String {
    let mut buf = Vec::with_capacity(name.len() + 1 + raw_input.len());
    buf.extend_from_slice(name.as_bytes());
    buf.push(0);
    buf.extend_from_slice(raw_input);
    crate::util::hash_hex(&buf)
}

/// What an error line is about, from its raw bytes (the text itself is never kept).
pub fn error_kind(raw: &[u8]) -> &'static str {
    let has = |n: &str| memchr::memmem::find(raw, n.as_bytes()).is_some();
    if has("usage limit") || has("usage_limit") || has("limit reached") {
        "limit"
    } else if has("rate_limit") || has("429") || has("Too Many Requests") {
        "rate_limit"
    } else if has("overloaded") || has("529") || has("503") {
        "overloaded"
    } else {
        "api_error"
    }
}

/// Estimated tokens of a result `len` bytes long (about four bytes a token).
pub fn tokens_of_len(len: usize) -> i64 {
    (len as i64 + 3) / 4
}

// --------------------------------------------------------------------------------- storage

/// Store a file's activity. Calls and results meet on the call id in either order; repeated
/// parses of the same lines change nothing.
pub fn store(tx: &Transaction, a: &Activity) -> Result<()> {
    if a.is_empty() {
        return Ok(());
    }
    let mut call = tx.prepare_cached(
        "INSERT INTO tool_call(source, call_id, session_id, event_key, ts, name, kind, file_path, input_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(source, call_id) DO UPDATE SET session_id = excluded.session_id,
             event_key = excluded.event_key, ts = excluded.ts, name = excluded.name,
             kind = excluded.kind, file_path = excluded.file_path, input_hash = excluded.input_hash",
    )?;
    for c in &a.calls {
        call.execute(params![
            c.source,
            c.call_id,
            c.session_id,
            c.event_key,
            c.ts,
            c.name,
            c.kind,
            c.file_path,
            c.input_hash
        ])?;
    }
    let mut res = tx.prepare_cached(
        "INSERT INTO tool_call(source, call_id, result_tokens, is_error) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(source, call_id) DO UPDATE SET result_tokens = excluded.result_tokens,
             is_error = excluded.is_error",
    )?;
    for r in &a.results {
        res.execute(params![r.source, r.call_id, r.tokens, r.is_error])?;
    }
    let mut err = tx.prepare_cached(
        "INSERT OR IGNORE INTO api_error(source, session_id, ts, kind) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for e in &a.errors {
        err.execute(params![e.source, e.session_id, e.ts, e.kind])?;
    }
    let mut tim = tx.prepare_cached(
        "INSERT INTO request_timing(event_key, first_ms, last_ms) VALUES (?1, ?2, ?3)
         ON CONFLICT(event_key) DO UPDATE SET first_ms = min(first_ms, excluded.first_ms),
             last_ms = max(last_ms, excluded.last_ms)",
    )?;
    for t in &a.timings {
        tim.execute(params![t.event_key, t.first_ms, t.last_ms])?;
    }
    let mut mark = tx.prepare_cached(
        "INSERT INTO session_mark(source, session_id, ts, kind, name, detail, value, value2, agent)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(source, session_id, ts, kind, name, detail, agent)
         DO UPDATE SET value = excluded.value, value2 = excluded.value2",
    )?;
    for m in &a.marks {
        mark.execute(params![
            m.source,
            m.session_id,
            m.ts,
            m.kind,
            m.name,
            m.detail.as_deref().unwrap_or(""),
            m.value,
            m.value2,
            m.agent.as_deref().unwrap_or("")
        ])?;
    }
    let mut agent =
        tx.prepare_cached("INSERT OR REPLACE INTO event_agent(event_key, agent) VALUES (?1, ?2)")?;
    for (key, id) in &a.agents {
        agent.execute(params![key, id])?;
    }
    Ok(())
}

// ------------------------------------------------------------------------------- filters

/// UTC bounds of the filters' local days, and the source list.
struct Span {
    from: i64,
    to: i64,
    sources: Vec<String>,
}

fn span(f: &Filters, b: &crate::tz::Bucketer) -> Span {
    Span {
        from: f.from_day.map_or(i64::MIN, |d| b.day_start_ms(d)),
        to: f.to_day.map_or(i64::MAX, |d| b.day_start_ms(d + 1)),
        sources: f.sources.clone(),
    }
}

impl Span {
    fn keep(&self, source: &str) -> bool {
        self.sources.is_empty() || self.sources.iter().any(|s| s == source)
    }
}

// ---------------------------------------------------------------------------- by action kind

/// Spend on one kind of action.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ActionSpend {
    pub kind: String,
    pub calls: i64,
    /// Requests that made calls of this kind (shared requests are split evenly).
    pub requests: f64,
    /// Tokens of those requests (split the same way).
    pub tokens: f64,
    pub cost: f64,
    /// Estimated tokens the results of these calls brought back into the context.
    pub result_tokens: i64,
}

/// Token and cost of requests by the kind of action they took. A request that made calls of
/// several kinds is split evenly between them; one with no tool call is a `reply`.
pub fn by_action(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    b: &crate::tz::Bucketer,
) -> Result<Vec<ActionSpend>> {
    let w = crate::query::event_where_as(f, "e");
    let col = mode.col();
    // Calls are made at most a few minutes before their request is counted: a day of margin
    // keeps every call of the requests in range while skipping the rest of the history.
    let sp = span(f, b);
    let mut range = String::new();
    if sp.from > i64::MIN {
        range.push_str(&format!(" AND ts >= {}", sp.from - 86_400_000));
    }
    if sp.to < i64::MAX {
        range.push_str(&format!(" AND ts < {}", sp.to + 86_400_000));
    }
    let sql = format!(
        "WITH k AS (SELECT event_key, kind, count(*) AS calls,
                           count(*) OVER (PARTITION BY event_key) AS n
                    FROM tool_call WHERE event_key IS NOT NULL{range}
                    GROUP BY event_key, kind)
         SELECT coalesce(k.kind, 'reply'), coalesce(sum(k.calls), 0),
                sum(1.0 / coalesce(k.n, 1)),
                sum((e.input + e.output + e.reasoning + e.cache_read + e.cache_write_5m + e.cache_write_1h) * 1.0 / coalesce(k.n, 1)),
                sum(coalesce(e.{col}, 0) / coalesce(k.n, 1))
         FROM usage_event e LEFT JOIN k ON k.event_key = e.dedup_key {}
         GROUP BY 1",
        w.sql
    );
    let mut st = conn.prepare(&sql)?;
    let mut rows: HashMap<String, ActionSpend> = st
        .query_map(params_from_iter(w.params.iter()), |r| {
            Ok(ActionSpend {
                kind: r.get(0)?,
                calls: r.get(1)?,
                requests: r.get(2)?,
                tokens: r.get(3)?,
                cost: r.get(4)?,
                result_tokens: 0,
            })
        })?
        .map(|r| r.map(|a| (a.kind.clone(), a)))
        .collect::<rusqlite::Result<_>>()?;
    // Result sizes, for the calls of the requests within the filters.
    let sql = format!(
        "SELECT c.kind, coalesce(sum(c.result_tokens), 0) FROM tool_call c
         JOIN usage_event e ON e.dedup_key = c.event_key {} GROUP BY c.kind",
        w.sql
    );
    let mut st = conn.prepare(&sql)?;
    let mut q = st.query(params_from_iter(w.params.iter()))?;
    while let Some(r) = q.next()? {
        let kind: String = r.get(0)?;
        if let Some(a) = rows.get_mut(&kind) {
            a.result_tokens = r.get(1)?;
        }
    }
    let mut out: Vec<ActionSpend> = rows.into_values().collect();
    out.sort_by_key(|a| {
        KINDS
            .iter()
            .position(|k| *k == a.kind)
            .unwrap_or(KINDS.len())
    });
    Ok(out)
}

// ------------------------------------------------------------------------------------ loops

/// Fewest identical calls in a row that count as a loop.
pub const LOOP_IDENTICAL: usize = 3;
/// Fewest calls in a row of the same tool on the same file that count as a loop.
pub const LOOP_SAME_TARGET: usize = 5;

/// A run of repeated calls in one session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Loop {
    pub source: String,
    pub session_id: String,
    pub project: Option<String>,
    pub name: String,
    pub kind: String,
    /// Same input every time (else the same tool on the same file).
    pub identical: bool,
    pub calls: i64,
    pub file_path: Option<String>,
    pub from: i64,
    pub to: i64,
    /// Tokens and cost of the requests that made these calls.
    pub tokens: i64,
    pub cost: f64,
}

/// Runs of identical (same tool, same input) or near-identical (same tool, same file) calls
/// in a row within a session, longest first.
pub fn loops(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    b: &crate::tz::Bucketer,
    limit: usize,
) -> Result<Vec<Loop>> {
    let sp = span(f, b);
    let col = mode.col();
    let mut st = conn.prepare(&format!(
        "SELECT c.source, c.session_id, c.name, c.kind, c.input_hash, c.file_path, c.ts, c.event_key,
                coalesce(e.input + e.output + e.reasoning + e.cache_read + e.cache_write_5m + e.cache_write_1h, 0),
                coalesce(e.{col}, 0)
         FROM tool_call c LEFT JOIN usage_event e ON e.dedup_key = c.event_key
         WHERE c.ts >= ?1 AND c.ts < ?2 AND c.session_id IS NOT NULL AND c.name IS NOT NULL
         ORDER BY c.source, c.session_id, c.ts, c.call_id"
    ))?;
    struct Row {
        source: String,
        session: String,
        name: String,
        kind: String,
        hash: Option<String>,
        file: Option<String>,
        ts: i64,
        key: Option<String>,
        tokens: i64,
        cost: f64,
    }
    let rows: Vec<Row> = st
        .query_map(params![sp.from, sp.to], |r| {
            Ok(Row {
                source: r.get(0)?,
                session: r.get(1)?,
                name: r.get(2)?,
                kind: r
                    .get::<_, Option<String>>(3)?
                    .unwrap_or_else(|| "other".into()),
                hash: r.get(4)?,
                file: r.get(5)?,
                ts: r.get(6)?,
                key: r.get(7)?,
                tokens: r.get(8)?,
                cost: r.get(9)?,
            })
        })?
        .filter(|r| r.as_ref().map_or(true, |r| sp.keep(&r.source)))
        .collect::<rusqlite::Result<_>>()?;

    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let a = &rows[i];
        let same_session =
            |r: &Row| r.source == a.source && r.session == a.session && r.name == a.name;
        // Identical run.
        let mut j = i + 1;
        while j < rows.len() && same_session(&rows[j]) && a.hash.is_some() && rows[j].hash == a.hash
        {
            j += 1;
        }
        let mut identical = true;
        if j - i < LOOP_IDENTICAL {
            // Same tool on the same file.
            identical = false;
            j = i + 1;
            while j < rows.len()
                && same_session(&rows[j])
                && a.file.is_some()
                && rows[j].file == a.file
            {
                j += 1;
            }
            if j - i < LOOP_SAME_TARGET {
                i += 1;
                continue;
            }
        }
        let run = &rows[i..j];
        let mut keys = HashSet::new();
        let (mut tokens, mut cost) = (0, 0.0);
        for r in run {
            if let Some(k) = &r.key {
                if keys.insert(k.clone()) {
                    tokens += r.tokens;
                    cost += r.cost;
                }
            }
        }
        out.push(Loop {
            source: a.source.clone(),
            session_id: a.session.clone(),
            project: None,
            name: a.name.clone(),
            kind: a.kind.clone(),
            identical,
            calls: run.len() as i64,
            file_path: a.file.clone(),
            from: a.ts,
            to: run[run.len() - 1].ts,
            tokens,
            cost,
        });
        i = j;
    }
    out.sort_by(|a, b| b.calls.cmp(&a.calls).then(b.cost.total_cmp(&a.cost)));
    out.truncate(limit);
    let mut pst = conn
        .prepare_cached("SELECT project_name FROM session WHERE source = ?1 AND session_id = ?2")?;
    for l in &mut out {
        l.project = pst
            .query_row(params![l.source, l.session_id], |r| r.get(0))
            .ok()
            .flatten();
    }
    Ok(out)
}

// ------------------------------------------------------------------------------ heavy files

/// A file the agents read again and again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HeavyFile {
    pub path: String,
    pub reads: i64,
    pub sessions: i64,
    /// Estimated tokens the reads brought into the context.
    pub tokens: i64,
    /// Those tokens at the input price of the model that read them.
    pub cost: f64,
    pub last: i64,
}

/// Files read at least twice, most reads first.
pub fn heavy_files(
    conn: &Connection,
    f: &Filters,
    b: &crate::tz::Bucketer,
    prices: &crate::pricing::PriceBook,
    limit: usize,
) -> Result<Vec<HeavyFile>> {
    let sp = span(f, b);
    let mut st = conn.prepare(
        "SELECT c.file_path, c.source, count(*), count(DISTINCT c.session_id),
                coalesce(sum(c.result_tokens), 0), max(c.ts), e.model_raw
         FROM tool_call c LEFT JOIN usage_event e ON e.dedup_key = c.event_key
         WHERE c.kind = 'read' AND c.file_path IS NOT NULL AND c.ts >= ?1 AND c.ts < ?2
         GROUP BY c.file_path, c.source, e.model_raw",
    )?;
    let mut files: HashMap<String, (HeavyFile, HashSet<String>)> = HashMap::new();
    let mut q = st.query(params![sp.from, sp.to])?;
    while let Some(r) = q.next()? {
        let source: String = r.get(1)?;
        if !sp.keep(&source) {
            continue;
        }
        let path: String = r.get(0)?;
        let tokens: i64 = r.get(4)?;
        let model: Option<String> = r.get(6)?;
        let per_token = model
            .as_deref()
            .and_then(|m| prices.resolve(m))
            .and_then(|k| prices.price_of(&k).map(|p| p.input))
            .unwrap_or(0.0);
        let e = files.entry(path.clone()).or_insert_with(|| {
            (
                HeavyFile {
                    path,
                    ..Default::default()
                },
                HashSet::new(),
            )
        });
        e.0.reads += r.get::<_, i64>(2)?;
        e.0.sessions += r.get::<_, i64>(3)?;
        e.0.tokens += tokens;
        e.0.cost += tokens as f64 * per_token;
        e.0.last = e.0.last.max(r.get(5)?);
        e.1.insert(source);
    }
    let mut out: Vec<HeavyFile> = files
        .into_values()
        .map(|(h, _)| h)
        .filter(|h| h.reads >= 2)
        .collect();
    out.sort_by(|a, b| b.reads.cmp(&a.reads).then(b.tokens.cmp(&a.tokens)));
    out.truncate(limit);
    Ok(out)
}

// ---------------------------------------------------------------------------------- errors

/// Errors and limit hits per day.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ErrorDay {
    pub day: i64,
    pub requests: i64,
    pub errors: i64,
    pub limit: i64,
    pub rate_limit: i64,
    pub overloaded: i64,
    pub api_error: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ErrorTool {
    pub source: String,
    pub requests: i64,
    pub errors: i64,
    /// errors ÷ (requests + errors).
    pub share: f64,
    pub by_kind: Vec<(String, i64)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ErrorStats {
    pub tools: Vec<ErrorTool>,
    pub days: Vec<ErrorDay>,
    pub share: f64,
}

/// Share of requests that hit a limit or an API error, by tool and by local day.
pub fn errors(conn: &Connection, f: &Filters, b: &crate::tz::Bucketer) -> Result<ErrorStats> {
    let sp = span(f, b);
    let w = Where::new(
        &Filters {
            models: Vec::new(),
            projects: Vec::new(),
            ..f.clone()
        },
        false,
        true,
    );
    let mut requests: HashMap<(String, i64), i64> = HashMap::new();
    {
        let sql = format!(
            "SELECT source, day, sum(events) FROM daily_rollup {} GROUP BY source, day",
            w.sql
        );
        let mut st = conn.prepare(&sql)?;
        let mut q = st.query(params_from_iter(w.params.iter()))?;
        while let Some(r) = q.next()? {
            requests.insert((r.get(0)?, r.get(1)?), r.get(2)?);
        }
    }
    let mut errs: HashMap<(String, i64), HashMap<String, i64>> = HashMap::new();
    {
        let mut st =
            conn.prepare("SELECT source, ts, kind FROM api_error WHERE ts >= ?1 AND ts < ?2")?;
        let mut q = st.query(params![sp.from, sp.to])?;
        while let Some(r) = q.next()? {
            let source: String = r.get(0)?;
            if !sp.keep(&source) {
                continue;
            }
            let day = b.bucket(r.get(1)?).0;
            *errs
                .entry((source, day))
                .or_default()
                .entry(r.get(2)?)
                .or_default() += 1;
        }
    }
    let mut tools: HashMap<String, ErrorTool> = HashMap::new();
    let mut days: HashMap<i64, ErrorDay> = HashMap::new();
    for ((source, day), n) in &requests {
        tools.entry(source.clone()).or_default().requests += n;
        days.entry(*day).or_default().requests += n;
    }
    for ((source, day), kinds) in &errs {
        let t = tools.entry(source.clone()).or_default();
        let d = days.entry(*day).or_default();
        for (k, n) in kinds {
            t.errors += n;
            d.errors += n;
            match t.by_kind.iter_mut().find(|(x, _)| x == k) {
                Some(e) => e.1 += n,
                None => t.by_kind.push((k.clone(), *n)),
            }
            match k.as_str() {
                "limit" => d.limit += n,
                "rate_limit" => d.rate_limit += n,
                "overloaded" => d.overloaded += n,
                _ => d.api_error += n,
            }
        }
    }
    let share = |e: i64, r: i64| {
        if e + r > 0 {
            e as f64 / (e + r) as f64
        } else {
            0.0
        }
    };
    let mut tools: Vec<ErrorTool> = tools
        .into_iter()
        .filter(|(_, t)| t.errors > 0)
        .map(|(s, mut t)| {
            t.source = s;
            t.share = share(t.errors, t.requests);
            t.by_kind.sort_by_key(|k| std::cmp::Reverse(k.1));
            t
        })
        .collect();
    tools.sort_by_key(|t| std::cmp::Reverse(t.errors));
    let (all_e, all_r) = days
        .values()
        .fold((0, 0), |(e, r), d| (e + d.errors, r + d.requests));
    let mut days: Vec<ErrorDay> = days
        .into_iter()
        .map(|(day, mut d)| {
            d.day = day;
            d
        })
        .collect();
    days.sort_by_key(|d| d.day);
    Ok(ErrorStats {
        tools,
        days,
        share: share(all_e, all_r),
    })
}

// ----------------------------------------------------------------------------------- speed

/// How fast a model answers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModelSpeed {
    pub model: String,
    pub source: String,
    pub requests: i64,
    /// Median time to the first part of the answer (ms).
    pub median_first_ms: i64,
    /// Median time to the whole answer (ms).
    pub median_total_ms: i64,
    /// Output tokens per second of answering (sum of output ÷ sum of answer time).
    pub tokens_per_sec: Option<f64>,
}

/// Longest gap that still counts as answering, not waiting for the user.
pub const MAX_ANSWER_MS: i64 = 15 * 60_000;

fn median(v: &mut [i64]) -> i64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[v.len() / 2]
}

/// Response time and output speed per model, from the logs that have timings.
pub fn speed(conn: &Connection, f: &Filters) -> Result<Vec<ModelSpeed>> {
    let w = crate::query::event_where_as(f, "e");
    let sql = format!(
        "SELECT e.model, e.source, t.first_ms, t.last_ms, e.output + e.reasoning
         FROM request_timing t JOIN usage_event e ON e.dedup_key = t.event_key {}",
        w.sql
    );
    let mut st = conn.prepare(&sql)?;
    let mut q = st.query(params_from_iter(w.params.iter()))?;
    /// First-part times, whole-answer times, output tokens and answering ms of one model.
    type Times = (Vec<i64>, Vec<i64>, i64, i64);
    let mut by: HashMap<(String, String), Times> = HashMap::new();
    while let Some(r) = q.next()? {
        let (first, last): (i64, i64) = (r.get(2)?, r.get(3)?);
        if first < 0 || last < first || last > MAX_ANSWER_MS {
            continue;
        }
        let e = by.entry((r.get(0)?, r.get(1)?)).or_default();
        e.0.push(first);
        e.1.push(last);
        let out: i64 = r.get(4)?;
        // Only answers that took measurable time count towards the speed.
        if last - first >= 500 || last >= 1000 {
            e.2 += out;
            e.3 += last;
        }
    }
    let mut out: Vec<ModelSpeed> = by
        .into_iter()
        .map(
            |((model, source), (mut first, mut total, toks, ms))| ModelSpeed {
                model,
                source,
                requests: first.len() as i64,
                median_first_ms: median(&mut first),
                median_total_ms: median(&mut total),
                tokens_per_sec: (ms > 0).then_some(toks as f64 / (ms as f64 / 1000.0)),
            },
        )
        .filter(|m| m.requests >= 3)
        .collect();
    out.sort_by_key(|m| std::cmp::Reverse(m.requests));
    Ok(out)
}

// --------------------------------------------------------------------------- cost per line

/// What an added line of code cost, per tool and model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LineCost {
    pub source: String,
    pub model: String,
    /// Cost given to commits (session cost × the commit's weight, by the model's share).
    pub cost: f64,
    /// Lines added (commit lines × the session's share, by the model's share of the cost).
    pub lines: f64,
    pub per_line: Option<f64>,
}

/// Cost per added line of committed code, through the git link.
pub fn line_cost(conn: &Connection, f: &Filters, mode: CostMode) -> Result<Vec<LineCost>> {
    let w = Where::new(f, true, true);
    let col = mode.col();
    let sql = format!(
        "WITH link AS (
             SELECT sc.source, sc.session_id, sum(sc.weight) AS w, sum(c.added * sc.share) AS lines
             FROM session_commit sc JOIN git_commit c ON c.repo_id = sc.repo_id AND c.hash = sc.hash
             GROUP BY sc.source, sc.session_id),
         s AS (SELECT source, session_id FROM session {}),
         m AS (SELECT e.source, e.session_id, e.model, sum(coalesce(e.{col}, 0)) AS cost
               FROM usage_event e JOIN link l ON l.source = e.source AND l.session_id = e.session_id
               GROUP BY e.source, e.session_id, e.model),
         tot AS (SELECT source, session_id, sum(cost) AS cost FROM m GROUP BY source, session_id)
         SELECT m.source, m.model, sum(m.cost * min(l.w, 1.0)),
                sum(CASE WHEN tot.cost > 0 THEN l.lines * m.cost / tot.cost
                         ELSE l.lines * 1.0 / (SELECT count(*) FROM m m2 WHERE m2.source = m.source AND m2.session_id = m.session_id) END)
         FROM m JOIN link l ON l.source = m.source AND l.session_id = m.session_id
         JOIN tot ON tot.source = m.source AND tot.session_id = m.session_id
         JOIN s ON s.source = m.source AND s.session_id = m.session_id
         GROUP BY m.source, m.model",
        w.sql
    );
    let mut st = conn.prepare(&sql)?;
    let mut out: Vec<LineCost> = st
        .query_map(params_from_iter(w.params.iter()), |r| {
            let cost: f64 = r.get(2)?;
            let lines: f64 = r.get(3)?;
            Ok(LineCost {
                source: r.get(0)?,
                model: r.get(1)?,
                cost,
                lines,
                per_line: (lines >= 1.0).then_some(cost / lines),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    out.sort_by(|a, b| b.cost.total_cmp(&a.cost));
    Ok(out)
}

// ----------------------------------------------------------------------- session what-if

/// A session's cost on another model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionAlt {
    pub model: String,
    pub provider: String,
    pub cost: f64,
    /// `cost` − the session's API-price cost (negative: cheaper).
    pub delta: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionWhatIf {
    pub actual: f64,
    pub models: Vec<String>,
    pub alternatives: Vec<SessionAlt>,
}

/// What a session would cost with all its requests on each catalog model.
pub fn session_what_if(
    conn: &Connection,
    source: &str,
    session_id: &str,
    prices: &crate::pricing::PriceBook,
) -> Result<SessionWhatIf> {
    let mut st = conn.prepare(
        "SELECT model, sum(input), sum(output), sum(reasoning), sum(cache_read), sum(cache_write_5m),
                sum(cache_write_1h), sum(coalesce(cost_api, 0))
         FROM usage_event WHERE source = ?1 AND session_id = ?2 GROUP BY model",
    )?;
    let mut tokens = crate::model::Tokens::default();
    let mut actual = 0.0;
    let mut models = Vec::new();
    let mut q = st.query(params![source, session_id])?;
    while let Some(r) = q.next()? {
        models.push(r.get::<_, String>(0)?);
        tokens.add(&crate::model::Tokens {
            input: r.get(1)?,
            output: r.get(2)?,
            reasoning: r.get(3)?,
            cache_read: r.get(4)?,
            cache_write_5m: r.get(5)?,
            cache_write_1h: r.get(6)?,
        });
        actual += r.get::<_, f64>(7)?;
    }
    let mut alternatives: Vec<SessionAlt> = prices
        .catalog_models()
        .into_iter()
        .filter_map(|m| {
            let key = prices.resolve(&m.id)?;
            let p = prices.price_of(&key)?;
            let cost = crate::pricing::cost(p, &key.key, &tokens, None);
            Some(SessionAlt {
                model: m.id,
                provider: m.provider,
                cost,
                delta: cost - actual,
            })
        })
        .collect();
    alternatives.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    Ok(SessionWhatIf {
        actual,
        models,
        alternatives,
    })
}

#[cfg(test)]
mod tests;
