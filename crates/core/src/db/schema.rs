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
];

pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

pub fn migrate(conn: &Connection) -> Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {}", i + 1))?;
        tx.commit()?;
    }
    Ok(())
}
