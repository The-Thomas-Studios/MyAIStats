//! Core data types shared by every source parser and the storage layer.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Stable identifier of a data source, e.g. `"claude_code"`.
pub type SourceId = &'static str;

/// Disjoint token buckets. The total is the plain sum of all fields.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub input: i64,
    pub output: i64,
    pub reasoning: i64,
    pub cache_read: i64,
    pub cache_write_5m: i64,
    pub cache_write_1h: i64,
}

impl Tokens {
    pub fn total(&self) -> i64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.reasoning)
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write_5m)
            .saturating_add(self.cache_write_1h)
    }

    pub fn is_zero(&self) -> bool {
        self.total() == 0
    }

    /// Prompt size of the request (used for the above-200k pricing tier).
    pub fn prompt(&self) -> i64 {
        self.input
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write_5m)
            .saturating_add(self.cache_write_1h)
    }

    pub fn cache_write(&self) -> i64 {
        self.cache_write_5m.saturating_add(self.cache_write_1h)
    }

    /// Clamp every bucket at zero.
    pub fn clamped(mut self) -> Self {
        self.input = self.input.max(0);
        self.output = self.output.max(0);
        self.reasoning = self.reasoning.max(0);
        self.cache_read = self.cache_read.max(0);
        self.cache_write_5m = self.cache_write_5m.max(0);
        self.cache_write_1h = self.cache_write_1h.max(0);
        self
    }

    pub fn add(&mut self, other: &Tokens) {
        self.input += other.input;
        self.output += other.output;
        self.reasoning += other.reasoning;
        self.cache_read += other.cache_read;
        self.cache_write_5m += other.cache_write_5m;
        self.cache_write_1h += other.cache_write_1h;
    }
}

/// One billed model response (or one aggregated row for sources that only have aggregates).
///
/// Never contains prompt or response text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageEvent {
    /// Globally unique key; the same response seen in several files maps to one row.
    pub dedup_key: String,
    pub source: String,
    pub session_id: Option<String>,
    pub project_path: Option<String>,
    pub model_raw: String,
    pub provider: Option<String>,
    /// UTC milliseconds.
    pub ts: i64,
    pub tokens: Tokens,
    /// What the tool itself reported, in USD.
    pub cost_reported: Option<f64>,
    pub is_subagent: bool,
    pub is_fast: bool,
    /// Dedup quality rank: when two copies of the same event disagree, the higher rank wins;
    /// equal ranks merge with a per-field maximum.
    pub quality: i64,
    /// The event is a cumulative snapshot (e.g. a per-session running total): a newer copy
    /// replaces the stored row instead of being merged with it.
    #[serde(default)]
    pub replace: bool,
}

impl UsageEvent {
    pub fn new(
        source: &str,
        dedup_key: impl Into<String>,
        model_raw: impl Into<String>,
        ts: i64,
    ) -> Self {
        Self {
            dedup_key: dedup_key.into(),
            source: source.to_string(),
            session_id: None,
            project_path: None,
            model_raw: model_raw.into(),
            provider: None,
            ts,
            tokens: Tokens::default(),
            cost_reported: None,
            is_subagent: false,
            is_fast: false,
            quality: 0,
            replace: false,
        }
    }
}

/// A rate-limit observation (real or estimated).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimitSnapshot {
    /// Tool id, e.g. `"codex"`, `"claude_code"`, `"antigravity"`.
    pub tool: String,
    /// Window id: `5h`, `weekly`, `model_weekly:<model>`, or an Antigravity bucket id.
    pub window: String,
    pub used_percent: Option<f64>,
    pub window_minutes: Option<i64>,
    /// UTC milliseconds.
    pub resets_at: Option<i64>,
    /// UTC milliseconds.
    pub observed_at: i64,
    pub is_estimate: bool,
    /// Where it came from: `codex_log`, `claude_transcript`, `claude_statusline`,
    /// `claude_oauth`, `antigravity_statusline`, `estimate`.
    pub origin: String,
    pub plan: Option<String>,
}

/// Why a row or line was skipped.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SkipStats {
    pub malformed: u64,
    pub no_usage: u64,
    pub zero_tokens: u64,
    pub sanity_failed: u64,
    pub duplicate: u64,
    pub other: u64,
}

impl SkipStats {
    pub fn total(&self) -> u64 {
        self.malformed
            + self.no_usage
            + self.zero_tokens
            + self.sanity_failed
            + self.duplicate
            + self.other
    }

    pub fn merge(&mut self, o: &SkipStats) {
        self.malformed += o.malformed;
        self.no_usage += o.no_usage;
        self.zero_tokens += o.zero_tokens;
        self.sanity_failed += o.sanity_failed;
        self.duplicate += o.duplicate;
        self.other += o.other;
    }
}

/// Where an incremental parse can resume.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FileCursor {
    /// Bytes consumed (for append-only text files) or 0.
    pub offset: u64,
    pub size: u64,
    pub mtime_ms: i64,
    /// SHA-256 (hex, truncated) of the first bytes of the file: detects rewrites.
    pub head_hash: String,
    /// Opaque parser state carried between incremental runs (JSON).
    #[serde(default)]
    pub state: serde_json::Value,
}

/// Result of parsing (part of) one file.
#[derive(Debug, Clone, Default)]
pub struct ParseOutput {
    pub events: Vec<UsageEvent>,
    pub cursor: FileCursor,
    pub limits: Vec<LimitSnapshot>,
    pub skipped: SkipStats,
    /// Non-fatal warnings (never contain message content).
    pub warnings: Vec<String>,
    /// True when the parser re-read the file from the start.
    pub full_reparse: bool,
    /// What the agent did: tool calls, their results' sizes, API errors and response times.
    pub activity: Activity,
}

/// Agent actions seen in a log. Names, kinds, file paths of reads and edits, sizes and hashes
/// only: never tool inputs, outputs or message text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Activity {
    pub calls: Vec<ToolCall>,
    pub results: Vec<ToolResult>,
    pub errors: Vec<ApiError>,
    pub timings: Vec<Timing>,
    /// Session moments: compactions, permission decisions, interruptions, skills, commands,
    /// subagent starts and the sizes of the fixed parts of the context.
    pub marks: Vec<Mark>,
    /// Which subagent made a request: `(dedup_key, agent id)`. Requests of the main agent are
    /// not listed.
    pub agents: Vec<(String, String)>,
}

impl Activity {
    pub fn is_empty(&self) -> bool {
        self.calls.is_empty()
            && self.results.is_empty()
            && self.errors.is_empty()
            && self.timings.is_empty()
            && self.marks.is_empty()
            && self.agents.is_empty()
    }
}

/// One tool call made by the model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolCall {
    pub source: String,
    /// The tool's own call id (unique per call).
    pub call_id: String,
    pub session_id: Option<String>,
    /// `dedup_key` of the request (usage event) that made the call.
    pub event_key: Option<String>,
    pub ts: i64,
    /// Tool name as the agent reports it (`Read`, `Bash`, `shell`, `mcp__server__tool`…).
    pub name: String,
    /// Action kind: read, command, search, edit, web, agent, mcp, other.
    pub kind: String,
    /// The file read or edited, for reads and edits only.
    pub file_path: Option<String>,
    /// Hash of the call's input, to spot repeated identical calls; the input is not kept.
    pub input_hash: Option<String>,
}

/// Size of a tool call's result (estimated tokens), never its content.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolResult {
    pub source: String,
    pub call_id: String,
    pub tokens: i64,
    pub is_error: bool,
}

/// An API error or limit hit the agent recorded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApiError {
    pub source: String,
    pub session_id: Option<String>,
    pub ts: i64,
    /// limit, rate_limit, overloaded, api_error.
    pub kind: String,
}

/// When a request's input was complete and when its answer started and ended.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Timing {
    /// `dedup_key` of the usage event.
    pub event_key: String,
    /// Time to the first part of the answer (ms).
    pub first_ms: i64,
    /// Time to the last part of the answer (ms).
    pub last_ms: i64,
}

/// A moment in a session that is not a request. Names only: a skill, an MCP server, a slash
/// command, a subagent type, a context file name. Never text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mark {
    pub source: String,
    pub session_id: String,
    pub ts: i64,
    /// See [`crate::efficiency::MarkKind`] for the kinds and what `name`, `detail`, `value` and
    /// `value2` hold for each.
    pub kind: String,
    pub name: String,
    pub detail: Option<String>,
    pub value: i64,
    pub value2: i64,
    /// The subagent whose log has the mark; `None` for the main agent.
    pub agent: Option<String>,
}
