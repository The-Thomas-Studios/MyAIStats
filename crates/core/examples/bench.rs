//! Query benchmark on synthetic data.
//!
//! `cargo run --release -p myaistats-core --example bench -- [events] [db-path]`
//! Generates `events` (default 1,000,000) synthetic events over two years, then times every
//! dashboard query. The target is < 200 ms per query.

use std::time::Instant;

use myaistats_core::api::Core;
use myaistats_core::demo;
use myaistats_core::env::Env;
use serde_json::{json, Value};

/// Commands whose result is cached; their cold time is reported and not held to 200 ms.
const CACHED: [&str; 16] = [
    "projects",
    "savings",
    "agent_actions",
    "agent_loops",
    "heavy_files",
    "model_speed",
    "line_cost",
    "active_hours",
    "efficiency",
    "waiting",
    "speed_days",
    "best_start",
    "work_kinds",
    "folder_costs",
    "languages",
    "survival",
];

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let events: u64 = args
        .first()
        .and_then(|a| a.parse().ok())
        .unwrap_or(1_000_000);
    let dir = tempfile::tempdir()?;
    let path = args
        .get(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| dir.path().join("bench.db"));
    let fresh = !path.exists();
    let mut core = Core::open(&path, Env::from_system())?;
    let now = chrono::Utc::now().timestamp_millis();
    core.now_override = Some(now);
    if fresh {
        let t = Instant::now();
        let n = {
            let mut db = myaistats_core::db::Db::open(&path)?;
            demo::generate(
                &mut db,
                events,
                730,
                now,
                42,
                &core.bucketer(),
                &core.prices(),
            )?
        };
        println!("generated {n} events in {:.1} s", t.elapsed().as_secs_f64());
    }
    let today = core.calendar().today;
    let year = chrono::Datelike::year(&myaistats_core::tz::date_from_day(today));
    let cases: Vec<(&str, Value)> = vec![
        ("facets", Value::Null),
        ("overview", json!({})),
        ("totals", json!({})),
        ("token_series day", json!({ "granularity": "day" })),
        ("token_series week", json!({ "granularity": "week" })),
        (
            "split_series model",
            json!({ "dimension": "model", "metric": "cost" }),
        ),
        ("breakdown source", json!({ "dimension": "source" })),
        ("breakdown model", json!({ "dimension": "model" })),
        ("breakdown project", json!({ "dimension": "project" })),
        ("preferences", json!({ "dimension": "source" })),
        ("what_if", json!({ "target": "claude-haiku-4-5" })),
        ("time_patterns", json!({})),
        ("projects", json!({})),
        ("sessions", json!({ "query": { "sort": "cost" } })),
        ("sessions search", json!({ "query": { "search": "atlas" } })),
        (
            "sessions search+cost",
            json!({ "query": { "search": "opus", "minCost": 1.0 } }),
        ),
        ("savings", json!({})),
        ("compare", json!({ "compareMode": "year" })),
        ("code_stats", json!({})),
        ("work_types", json!({ "granularity": "week" })),
        ("achievements", Value::Null),
        ("overview tag", json!({ "filters": { "tags": [1, 2] } })),
        ("limits", Value::Null),
        ("budgets", Value::Null),
        ("subscriptions", json!({})),
        ("sources", Value::Null),
        ("wrapped year", json!({ "year": year })),
        ("city", json!({ "year": year })),
        ("card_svg", json!({})),
        ("reports", Value::Null),
        ("interop_batches", Value::Null),
        ("agent_actions", json!({})),
        (
            "agent_actions 30d",
            json!({ "filters": { "fromDay": today - 29 } }),
        ),
        (
            "agent_loops 30d",
            json!({ "filters": { "fromDay": today - 29 } }),
        ),
        ("agent_loops", json!({})),
        ("heavy_files", json!({})),
        ("api_errors", json!({})),
        ("model_speed", json!({})),
        ("line_cost", json!({})),
        ("plan_advice", Value::Null),
        ("active_hours", json!({})),
        (
            "active_hours 30d",
            json!({ "filters": { "fromDay": today - 29 } }),
        ),
        (
            "efficiency 30d",
            json!({ "filters": { "fromDay": today - 29 } }),
        ),
        (
            "waiting 30d",
            json!({ "filters": { "fromDay": today - 29 } }),
        ),
        ("waiting", json!({})),
        (
            "speed_days 30d",
            json!({ "filters": { "fromDay": today - 29 } }),
        ),
        ("best_start", json!({})),
        ("work_kinds", json!({})),
        (
            "work_kinds 30d",
            json!({ "filters": { "fromDay": today - 29 } }),
        ),
        ("folder_costs", json!({})),
        (
            "folder_costs 30d",
            json!({ "filters": { "fromDay": today - 29 } }),
        ),
        ("languages", json!({})),
        ("survival", json!({})),
        (
            "session_work",
            json!({ "source": "claude_code", "sessionId": "demo-spike-session" }),
        ),
        ("accounts", Value::Null),
        (
            "overview 30d account",
            json!({ "filters": { "accounts": [2], "fromDay": today - 29 } }),
        ),
        (
            "token_series account",
            json!({ "granularity": "day", "filters": { "accounts": [2] } }),
        ),
        ("search", json!({ "text": "atlas" })),
        (
            "overview 30d codex",
            json!({ "filters": { "sources": ["codex"], "fromDay": today - 29 } }),
        ),
    ];
    let mut worst = 0.0f64;
    for (name, args) in cases {
        let cmd = name.split(' ').next().unwrap();
        if CACHED.contains(&cmd) {
            // Cached until the data changes: report the cold call.
            let t = Instant::now();
            core.call(cmd, args.clone())?;
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            println!("{name:<24} {ms:>8.1} ms  (cold; cached until the data changes)");
            continue;
        }
        core.call(cmd, args.clone())?; // warm-up
        let t = Instant::now();
        let runs = 3;
        for _ in 0..runs {
            core.call(cmd, args.clone())?;
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0 / runs as f64;
        worst = worst.max(ms);
        println!("{name:<24} {ms:>8.1} ms");
    }
    let info = core.app_info(false)?;
    println!(
        "events in db: {}  worst query: {worst:.1} ms  ({})",
        info.events,
        if worst < 200.0 { "OK" } else { "SLOW" }
    );
    Ok(())
}
