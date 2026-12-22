//! Versioned schema migrations (hand-written SQL, tracked with `PRAGMA user_version`).

use anyhow::Result;
use rusqlite::Connection;

const MIGRATIONS: &[&str] = &[
    // v1
    r#"
CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE source_file (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    source TEXT NOT NULL,
    machine TEXT NOT NULL DEFAULT '',
    size INTEGER,
    mtime INTEGER,
    head_hash TEXT,
    cursor TEXT,
    parser_version INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    events INTEGER NOT NULL DEFAULT 0,
    skipped INTEGER NOT NULL DEFAULT 0,
    last_parsed_at INTEGER
);
CREATE INDEX ix_source_file_source ON source_file(source);

CREATE TABLE usage_event (
    id INTEGER PRIMARY KEY,
    dedup_key TEXT NOT NULL UNIQUE,
    source TEXT NOT NULL,
    machine TEXT NOT NULL DEFAULT '',
    session_id TEXT,
    project_path TEXT,
    project_name TEXT,
    model_raw TEXT NOT NULL,
    model TEXT NOT NULL,
    provider TEXT,
    ts INTEGER NOT NULL,
    day INTEGER NOT NULL,
    hour INTEGER NOT NULL,
    dow INTEGER NOT NULL,
    input INTEGER NOT NULL DEFAULT 0,
    output INTEGER NOT NULL DEFAULT 0,
    reasoning INTEGER NOT NULL DEFAULT 0,
    cache_read INTEGER NOT NULL DEFAULT 0,
    cache_write_5m INTEGER NOT NULL DEFAULT 0,
    cache_write_1h INTEGER NOT NULL DEFAULT 0,
    cost_reported REAL,
    cost_api REAL,
    price_source TEXT NOT NULL DEFAULT 'unknown',
    is_subagent INTEGER NOT NULL DEFAULT 0,
    is_fast INTEGER NOT NULL DEFAULT 0,
    quality INTEGER NOT NULL DEFAULT 0,
    file_id INTEGER REFERENCES source_file(id) ON DELETE SET NULL
);
CREATE INDEX ix_event_ts ON usage_event(ts);
CREATE INDEX ix_event_day ON usage_event(day);
CREATE INDEX ix_event_session ON usage_event(source, session_id, ts);
CREATE INDEX ix_event_model ON usage_event(model);

CREATE TABLE session (
    source TEXT NOT NULL,
    session_id TEXT NOT NULL,
    machine TEXT NOT NULL DEFAULT '',
    start_ts INTEGER NOT NULL,
    end_ts INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL,
    active_ms INTEGER NOT NULL,
    events INTEGER NOT NULL,
    input INTEGER NOT NULL,
    output INTEGER NOT NULL,
    reasoning INTEGER NOT NULL,
    cache_read INTEGER NOT NULL,
    cache_write_5m INTEGER NOT NULL,
    cache_write_1h INTEGER NOT NULL,
    total_tokens INTEGER NOT NULL,
    cost_api REAL NOT NULL,
    cost_reported REAL NOT NULL,
    cost_best REAL NOT NULL,
    main_model TEXT,
    project_path TEXT,
    project_name TEXT,
    start_day INTEGER NOT NULL,
    has_subagents INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (source, session_id)
);
CREATE INDEX ix_session_start ON session(start_ts);
CREATE INDEX ix_session_project ON session(project_name);

-- Hourly granularity in the user's time zone; `day` is the local day number.
CREATE TABLE daily_rollup (
    day INTEGER NOT NULL,
    hour INTEGER NOT NULL,
    dow INTEGER NOT NULL,
    source TEXT NOT NULL,
    model TEXT NOT NULL,
    project_name TEXT NOT NULL,
    machine TEXT NOT NULL,
    events INTEGER NOT NULL,
    sessions INTEGER NOT NULL,
    input INTEGER NOT NULL,
    output INTEGER NOT NULL,
    reasoning INTEGER NOT NULL,
    cache_read INTEGER NOT NULL,
    cache_write_5m INTEGER NOT NULL,
    cache_write_1h INTEGER NOT NULL,
    cost_api REAL NOT NULL,
    cost_reported REAL NOT NULL,
    cost_best REAL NOT NULL,
    unpriced_events INTEGER NOT NULL,
    PRIMARY KEY (day, hour, source, model, project_name, machine)
) WITHOUT ROWID;

CREATE TABLE price (
    model_key TEXT PRIMARY KEY,
    provider TEXT,
    input REAL NOT NULL,
    output REAL NOT NULL,
    cache_read REAL,
    cache_write REAL,
    cache_write_1h REAL,
    input_above_200k REAL,
    output_above_200k REAL,
    cache_read_above_200k REAL,
    cache_write_above_200k REAL,
    cache_write_1h_above_200k REAL,
    tier_threshold INTEGER,
    fast_multiplier REAL,
    fetched_at INTEGER,
    origin TEXT NOT NULL
);

CREATE TABLE price_override (
    model_key TEXT PRIMARY KEY,
    provider TEXT,
    input REAL NOT NULL,
    output REAL NOT NULL,
    cache_read REAL,
    cache_write REAL,
    cache_write_1h REAL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE subscription (
    id INTEGER PRIMARY KEY,
    tool TEXT NOT NULL,
    plan TEXT NOT NULL,
    monthly_price REAL NOT NULL,
    currency TEXT NOT NULL DEFAULT 'USD',
    start_date TEXT,
    end_date TEXT
);

CREATE TABLE limit_snapshot (
    id INTEGER PRIMARY KEY,
    tool TEXT NOT NULL,
    window TEXT NOT NULL,
    used_percent REAL,
    window_minutes INTEGER,
    resets_at INTEGER,
    observed_at INTEGER NOT NULL,
    is_estimate INTEGER NOT NULL DEFAULT 0,
    origin TEXT NOT NULL,
    plan TEXT,
    UNIQUE (tool, window, origin, observed_at)
);
CREATE INDEX ix_limit_tool ON limit_snapshot(tool, window, observed_at);

CREATE TABLE budget (
    id INTEGER PRIMARY KEY,
    period TEXT NOT NULL CHECK (period IN ('daily','weekly','monthly')),
    kind TEXT NOT NULL CHECK (kind IN ('usd','tokens')),
    amount REAL NOT NULL,
    tool TEXT
);

CREATE TABLE achievement (
    id TEXT PRIMARY KEY,
    unlocked_at INTEGER,
    progress REAL NOT NULL DEFAULT 0,
    notified INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE import_log (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    file_name TEXT NOT NULL,
    imported_at INTEGER NOT NULL,
    rows INTEGER NOT NULL,
    skipped INTEGER NOT NULL,
    message TEXT
);

CREATE TABLE notification_log (key TEXT PRIMARY KEY, sent_at INTEGER NOT NULL);
"#,
    // v2: context windows, anomaly dismissals, incremental snapshot files
    r#"
ALTER TABLE price ADD COLUMN context_window INTEGER;

-- An anomaly the user marked as expected; `tool` is '' for the all-tools anomaly.
CREATE TABLE anomaly_dismissed (
    day INTEGER NOT NULL,
    tool TEXT NOT NULL,
    dismissed_at INTEGER NOT NULL,
    PRIMARY KEY (day, tool)
);
"#,
    // v3: tags, notes, auto-tag rules, git attribution, session search
    r#"
-- Built-in tags have a fixed `name` (translated in the UI) and no colour of their own.
CREATE TABLE tag (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    color TEXT,
    builtin INTEGER NOT NULL DEFAULT 0
);
INSERT INTO tag(name, builtin) VALUES ('bug', 1), ('feature', 1), ('refactor', 1), ('experiment', 1),
    ('learning', 1), ('docs', 1);

-- `rule_id` is set for tags added by an auto-tag rule (removed with the rule).
CREATE TABLE session_tag (
    source TEXT NOT NULL,
    session_id TEXT NOT NULL,
    tag_id INTEGER NOT NULL REFERENCES tag(id) ON DELETE CASCADE,
    rule_id INTEGER,
    PRIMARY KEY (source, session_id, tag_id)
);
CREATE INDEX ix_session_tag_tag ON session_tag(tag_id);

-- The user's own note on a session (never text read from a tool).
CREATE TABLE session_note (
    source TEXT NOT NULL,
    session_id TEXT NOT NULL,
    note TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (source, session_id)
);

CREATE TABLE tag_rule (
    id INTEGER PRIMARY KEY,
    tag_id INTEGER NOT NULL REFERENCES tag(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('project', 'branch_prefix', 'tool')),
    pattern TEXT NOT NULL
);

CREATE TABLE git_repo (
    id INTEGER PRIMARY KEY,
    root TEXT NOT NULL UNIQUE,
    user_email TEXT,
    scanned_at INTEGER NOT NULL DEFAULT 0,
    head TEXT
);

-- Only the user's own commits; only hash, time, first subject line (NULL when commit messages
-- are hidden) and line counts without lockfiles and generated files are stored.
CREATE TABLE git_commit (
    repo_id INTEGER NOT NULL REFERENCES git_repo(id) ON DELETE CASCADE,
    hash TEXT NOT NULL,
    ts INTEGER NOT NULL,
    subject TEXT,
    added INTEGER NOT NULL,
    deleted INTEGER NOT NULL,
    pr INTEGER,
    branch TEXT,
    ai_trailer INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (repo_id, hash)
);
CREATE INDEX ix_git_commit_ts ON git_commit(repo_id, ts);

-- Session -> commit attribution. `weight` is the share of the session's cost given to the
-- commit (by changed lines); `share` is the session's share of the commit (by active time).
CREATE TABLE session_commit (
    source TEXT NOT NULL,
    session_id TEXT NOT NULL,
    repo_id INTEGER NOT NULL,
    hash TEXT NOT NULL,
    confidence TEXT NOT NULL CHECK (confidence IN ('high', 'medium')),
    weight REAL NOT NULL,
    share REAL NOT NULL,
    PRIMARY KEY (source, session_id, repo_id, hash)
);
CREATE INDEX ix_session_commit_commit ON session_commit(repo_id, hash);

-- Full-text search over our own session metadata. `session_key.rowid` is the FTS rowid.
CREATE TABLE session_key (
    id INTEGER PRIMARY KEY,
    source TEXT NOT NULL,
    session_id TEXT NOT NULL,
    UNIQUE (source, session_id)
);
-- Fast-mode requests are rare; the savings analysis reads them through this index.
CREATE INDEX ix_event_fast ON usage_event(day) WHERE is_fast = 1;

CREATE VIRTUAL TABLE session_fts USING fts5(text, tokenize = 'unicode61 remove_diacritics 2');
"#,
    // v4: weekly reports
    r#"
CREATE TABLE weekly_report (
    week TEXT PRIMARY KEY,
    from_day INTEGER NOT NULL,
    to_day INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    data TEXT NOT NULL
);
"#,
    // v5: aggregates imported from ccusage / Tokscale JSON
    r#"
CREATE TABLE import_batch (
    id INTEGER PRIMARY KEY,
    origin TEXT NOT NULL,
    format TEXT NOT NULL,
    file_name TEXT NOT NULL,
    imported_at INTEGER NOT NULL
);
CREATE TABLE imported_aggregate (
    id INTEGER PRIMARY KEY,
    batch INTEGER NOT NULL REFERENCES import_batch(id) ON DELETE CASCADE,
    origin TEXT NOT NULL,
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    day INTEGER,
    source TEXT NOT NULL,
    model TEXT NOT NULL,
    project_path TEXT NOT NULL DEFAULT '',
    session_id TEXT NOT NULL DEFAULT '',
    start_ts INTEGER,
    end_ts INTEGER,
    input INTEGER NOT NULL,
    output INTEGER NOT NULL,
    reasoning INTEGER NOT NULL,
    cache_read INTEGER NOT NULL,
    cache_write_5m INTEGER NOT NULL,
    cache_write_1h INTEGER NOT NULL,
    cost REAL NOT NULL,
    messages INTEGER NOT NULL,
    UNIQUE (origin, kind, key, source, model, project_path, session_id)
);
CREATE INDEX imported_aggregate_batch ON imported_aggregate(batch);
"#,
    // Subscriptions billed every N months; `monthly_price` now holds the price per period.
    r#"
ALTER TABLE subscription ADD COLUMN period_months INTEGER NOT NULL DEFAULT 1;
"#,
    // Limits are no longer estimated: only values read from the tools themselves are kept.
    r#"
DELETE FROM limit_snapshot WHERE is_estimate = 1;
"#,
    // Extra usage, saved (banked) resets and the ledger of limit resets.
    r#"
CREATE TABLE extra_usage (
    id INTEGER PRIMARY KEY,
    tool TEXT NOT NULL,
    observed_at INTEGER NOT NULL,
    is_enabled INTEGER NOT NULL,
    monthly_limit REAL,
    used REAL,
    utilization REAL,
    spend TEXT,
    UNIQUE (tool, observed_at)
);
CREATE TABLE banked_state (
    id INTEGER PRIMARY KEY,
    tool TEXT NOT NULL,
    observed_at INTEGER NOT NULL,
    eligible INTEGER NOT NULL,
    reason TEXT,
    grants TEXT NOT NULL,
    UNIQUE (tool, observed_at)
);
CREATE TABLE limit_reset (
    id INTEGER PRIMARY KEY,
    tool TEXT NOT NULL,
    window TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('scheduled','unscheduled','banked')),
    at INTEGER NOT NULL,
    used_before REAL,
    used_after REAL,
    expected_at INTEGER,
    value_usd REAL,
    label TEXT,
    UNIQUE (tool, window, at)
);
CREATE INDEX ix_limit_reset_at ON limit_reset(at);
"#,
    // Agent actions: tool calls (name, kind, file path of reads and edits, input hash, result
    // size), API errors and response times. No inputs, outputs or text.
    r#"
CREATE TABLE tool_call (
    source TEXT NOT NULL,
    call_id TEXT NOT NULL,
    session_id TEXT,
    event_key TEXT,
    ts INTEGER,
    name TEXT,
    kind TEXT,
    file_path TEXT,
    input_hash TEXT,
    result_tokens INTEGER,
    is_error INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (source, call_id)
);
CREATE INDEX ix_tool_call_session ON tool_call(source, session_id, ts);
CREATE INDEX ix_tool_call_ts ON tool_call(ts);
CREATE INDEX ix_tool_call_event ON tool_call(event_key);
CREATE TABLE api_error (
    source TEXT NOT NULL,
    session_id TEXT,
    ts INTEGER NOT NULL,
    kind TEXT NOT NULL,
    UNIQUE (source, session_id, ts, kind)
);
CREATE INDEX ix_api_error_ts ON api_error(ts);
CREATE TABLE request_timing (
    event_key TEXT PRIMARY KEY,
    first_ms INTEGER NOT NULL,
    last_ms INTEGER NOT NULL
);
"#,
    // Cloud tasks counted by an opt-in request (Codex cloud): id, times and a status word only.
    r#"
CREATE TABLE cloud_task (
    tool TEXT NOT NULL,
    id TEXT NOT NULL,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER,
    status TEXT,
    PRIMARY KEY (tool, id)
);
CREATE INDEX ix_cloud_task_created ON cloud_task(tool, created_ms);
"#,
    // Session moments (compactions, permission decisions, interruptions, skills, commands,
    // subagent starts, sizes of fixed context parts) and the subagent of each request. Names and
    // numbers only.
    r#"
CREATE TABLE session_mark (
    source TEXT NOT NULL,
    session_id TEXT NOT NULL,
    ts INTEGER NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    detail TEXT NOT NULL DEFAULT '',
    value INTEGER NOT NULL DEFAULT 0,
    value2 INTEGER NOT NULL DEFAULT 0,
    agent TEXT NOT NULL DEFAULT '',
    UNIQUE (source, session_id, ts, kind, name, detail, agent)
);
CREATE INDEX ix_session_mark_ts ON session_mark(ts);
CREATE INDEX ix_session_mark_session ON session_mark(source, session_id);
CREATE TABLE event_agent (
    event_key TEXT PRIMARY KEY,
    agent TEXT NOT NULL
);
"#,
    // Work types set by hand, and code survival: lines of a linked commit still attributed to it
    // `horizon` days later (`alive` NULL when the commit was not on the main line by then).
    r#"
CREATE TABLE session_work (
    source TEXT NOT NULL,
    session_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    PRIMARY KEY (source, session_id)
);
CREATE TABLE code_survival (
    repo_id INTEGER NOT NULL REFERENCES git_repo(id) ON DELETE CASCADE,
    hash TEXT NOT NULL,
    horizon INTEGER NOT NULL,
    added INTEGER NOT NULL,
    alive INTEGER,
    PRIMARY KEY (repo_id, hash, horizon)
);
"#,
    // Accounts: the logins seen in each tool's config folder, when each was first seen there,
    // and the account of every local session and limit observation.
    r#"
CREATE TABLE account (
    id INTEGER PRIMARY KEY,
    source TEXT NOT NULL,
    key TEXT NOT NULL,
    email TEXT,
    org TEXT,
    plan TEXT,
    name TEXT,
    first_seen INTEGER NOT NULL,
    last_seen INTEGER NOT NULL,
    UNIQUE (source, key)
);
CREATE TABLE account_login (
    source TEXT NOT NULL,
    root TEXT NOT NULL,
    since INTEGER NOT NULL,
    account_id INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    main INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (source, root, since)
);
CREATE TABLE session_account (
    source TEXT NOT NULL,
    session_id TEXT NOT NULL,
    account_id INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    PRIMARY KEY (source, session_id)
);
CREATE INDEX ix_session_account ON session_account(account_id);
ALTER TABLE limit_snapshot ADD COLUMN account_id INTEGER;
"#,
    // Claude's 5-hour and weekly windows were also stored under Anthropic's other names for them.
    r#"
UPDATE OR IGNORE limit_snapshot SET window = '5h' WHERE tool = 'claude_code' AND window = 'session';
UPDATE OR IGNORE limit_snapshot SET window = 'weekly' WHERE tool = 'claude_code' AND window = 'weekly_all';
DELETE FROM limit_snapshot WHERE tool = 'claude_code' AND window IN ('session', 'weekly_all');
UPDATE OR IGNORE limit_reset SET window = '5h' WHERE tool = 'claude_code' AND window = 'session';
UPDATE OR IGNORE limit_reset SET window = 'weekly' WHERE tool = 'claude_code' AND window = 'weekly_all';
DELETE FROM limit_reset WHERE tool = 'claude_code' AND window IN ('session', 'weekly_all');
"#,
];

pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

pub fn migrate(conn: &Connection) -> Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {}", i + 1))?;
        if i + 1 == 3 {
            // Index the sessions that existed before search was added.
            tx.execute_batch(
                "CREATE TEMP TABLE IF NOT EXISTS dirty_session(source TEXT, session_id TEXT, PRIMARY KEY(source, session_id));
                 DELETE FROM dirty_session;
                 INSERT INTO dirty_session SELECT source, session_id FROM session;",
            )?;
            tx.execute_batch(super::SEARCH_REFRESH_SQL)?;
        }
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_stored_under_two_names_are_merged() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        // Back to the version before the merge, with what it stored.
        let merge = MIGRATIONS
            .iter()
            .position(|m| m.contains("'weekly_all'"))
            .unwrap();
        conn.execute_batch(&format!("PRAGMA user_version = {merge}"))
            .unwrap();
        for (tool, window, at) in [
            ("claude_code", "5h", 1),
            ("claude_code", "session", 1),
            ("claude_code", "weekly_all", 2),
            ("other", "session", 1),
        ] {
            conn.execute(
                "INSERT INTO limit_snapshot(tool, window, observed_at, origin) VALUES(?1, ?2, ?3, 'x')",
                rusqlite::params![tool, window, at],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO limit_reset(tool, window, kind, at) VALUES(?1, ?2, 'scheduled', ?3)",
                rusqlite::params![tool, window, at],
            )
            .unwrap();
        }
        migrate(&conn).unwrap();
        for table in ["limit_snapshot", "limit_reset"] {
            let mut st = conn
                .prepare(&format!(
                    "SELECT tool || ':' || window FROM {table} ORDER BY 1"
                ))
                .unwrap();
            let got: Vec<String> = st
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert_eq!(
                got,
                ["claude_code:5h", "claude_code:weekly", "other:session"]
            );
        }
    }
}
