//! Scan this machine and print totals per source and per day.
//!
//! ```text
//! cargo run -p myaistats-core --release --example scan -- [--home DIR] [--db FILE] [--tz ZONE] [--days N]
//!     [--compare-ccusage FILE]
//! ```
//!
//! `--compare-ccusage` takes the output of `npx ccusage@latest daily --json` and prints the
//! per-day difference in total tokens for Claude Code.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result};
use myaistats_core::db::Db;
use myaistats_core::env::{Env, Os};
use myaistats_core::pricing::fetch;
use myaistats_core::scanner::{plan_roots, scan, ScanCtx, ScanSettings};
use myaistats_core::tz::{date_from_day, Bucketer};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut home: Option<PathBuf> = None;
    let mut db_path: Option<PathBuf> = None;
    let mut tz = Bucketer::system_tz_name();
    let mut days = 14i64;
    let mut compare: Option<PathBuf> = None;
    let mut refresh_prices = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--home" => home = args.next().map(PathBuf::from),
            "--db" => db_path = args.next().map(PathBuf::from),
            "--tz" => tz = args.next().context("--tz needs a value")?,
            "--days" => days = args.next().context("--days needs a value")?.parse()?,
            "--compare-ccusage" => compare = args.next().map(PathBuf::from),
            "--refresh-prices" => refresh_prices = true,
            other => anyhow::bail!("unknown argument {other}"),
        }
    }

    let env = match home {
        Some(h) => Env::with_home(h, Os::current()),
        None => Env::from_system(),
    };
    let tmp = tempfile::tempdir()?;
    let db_path = db_path.unwrap_or_else(|| tmp.path().join("scan.db"));
    let mut db = Db::open(&db_path)?;
    let bucketer = Bucketer::from_name(&tz);
    if refresh_prices {
        let now = chrono::Utc::now().timestamp_millis();
        let out = fetch::refresh_if_stale(&mut db, now, true, fetch::download)?;
        println!("prices: {:?}, {} models", out.status, out.models);
    }
    let prices = fetch::load_book(&mut db)?;
    let cancel = AtomicBool::new(false);
    let roots = plan_roots(&env, &ScanSettings::default());
    let progress = |p: myaistats_core::scanner::Progress| {
        if p.phase == "parse" && p.files_total > 0 {
            eprint!(
                "\rparsing {}/{} files, {} events   ",
                p.files_done, p.files_total, p.events
            );
        }
    };
    let ctx = ScanCtx {
        bucketer: &bucketer,
        prices: &prices,
        cancel: &cancel,
        progress: &progress,
    };
    let report = scan(&mut db, &roots, &ctx)?;
    eprintln!();
    println!(
        "scanned {} files ({} parsed, {} unchanged) in {} ms; {} events inserted, {} merged; tz {tz}",
        report.files_seen,
        report.files_parsed,
        report.files_unchanged,
        report.duration_ms,
        report.events_inserted,
        report.events_updated
    );
    for d in &report.sources {
        if d.files_seen == 0 && d.errors.is_empty() {
            continue;
        }
        println!(
            "  {:<14} files {:>6}  events {:>9}  skipped {:>6}  errors {}",
            d.source,
            d.files_seen,
            d.events,
            d.skipped.total(),
            d.errors.len()
        );
        for (p, e) in d.errors.iter().take(3) {
            println!("      ! {p}: {e}");
        }
    }

    println!("\nTotals per source (all time):");
    let mut stmt = db.conn.prepare(
        "SELECT source, SUM(events), SUM(input), SUM(output), SUM(reasoning), SUM(cache_read),
                SUM(cache_write_5m + cache_write_1h), SUM(cost_best)
         FROM daily_rollup GROUP BY source ORDER BY 2 DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, f64>(7)?,
        ))
    })?;
    println!(
        "  {:<14} {:>8} {:>13} {:>11} {:>11} {:>14} {:>12} {:>10}",
        "source", "events", "input", "output", "reasoning", "cache_read", "cache_write", "cost $"
    );
    for r in rows {
        let (s, e, i, o, re, cr, cw, c) = r?;
        println!("  {s:<14} {e:>8} {i:>13} {o:>11} {re:>11} {cr:>14} {cw:>12} {c:>10.2}");
    }

    println!("\nLast {days} days (total tokens per source):");
    let today = bucketer.today(chrono::Utc::now().timestamp_millis());
    let mut stmt = db.conn.prepare(
        "SELECT day, source, SUM(input+output+reasoning+cache_read+cache_write_5m+cache_write_1h), SUM(cost_best)
         FROM daily_rollup WHERE day > ?1 GROUP BY day, source ORDER BY day, source",
    )?;
    let rows = stmt.query_map([today - days], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, f64>(3)?,
        ))
    })?;
    for r in rows {
        let (day, s, t, c) = r?;
        println!("  {}  {s:<14} {t:>14}  ${c:.2}", date_from_day(day));
    }

    let mut stmt = db.conn.prepare(
        "SELECT source, model_raw, count(*), SUM(input+output+reasoning+cache_read+cache_write_5m+cache_write_1h)
         FROM usage_event WHERE price_source='unknown' GROUP BY source, model_raw ORDER BY 4 DESC",
    )?;
    let unpriced: Vec<(String, String, i64, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    println!("\nModels without price: {}", unpriced.len());
    for (s, m, n, t) in unpriced {
        println!("  {s:<14} {m:<40} {n:>8} events {t:>14} tokens");
    }

    if let Some(path) = compare {
        compare_ccusage(&db, &path)?;
    }
    Ok(())
}

/// Compare Claude Code daily totals with `ccusage daily --json`.
fn compare_ccusage(db: &Db, path: &PathBuf) -> Result<()> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let mut theirs: BTreeMap<String, i64> = BTreeMap::new();
    let mut theirs_cost: BTreeMap<String, f64> = BTreeMap::new();
    for d in v["daily"].as_array().into_iter().flatten() {
        let date = d["date"]
            .as_str()
            .or(d["period"].as_str())
            .unwrap_or_default()
            .to_string();
        let t = d["totalTokens"].as_i64().unwrap_or_else(|| {
            [
                "inputTokens",
                "outputTokens",
                "cacheCreationTokens",
                "cacheReadTokens",
            ]
            .iter()
            .map(|k| d[*k].as_i64().unwrap_or(0))
            .sum()
        });
        theirs.insert(date.clone(), t);
        theirs_cost.insert(date, d["totalCost"].as_f64().unwrap_or(0.0));
    }
    let mut stmt = db.conn.prepare(
        "SELECT day, SUM(input+output+reasoning+cache_read+cache_write_5m+cache_write_1h)
         FROM daily_rollup WHERE source='claude_code' GROUP BY day",
    )?;
    let ours: BTreeMap<String, i64> = stmt
        .query_map([], |r| {
            Ok((date_from_day(r.get(0)?).to_string(), r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    println!("\nClaude Code vs ccusage (total tokens):");
    let (mut a, mut b) = (0i64, 0i64);
    for date in theirs
        .keys()
        .chain(ours.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let o = ours.get(date).copied().unwrap_or(0);
        let t = theirs.get(date).copied().unwrap_or(0);
        a += o;
        b += t;
        let pct = if t > 0 {
            (o - t) as f64 * 100.0 / t as f64
        } else {
            0.0
        };
        let flag = if pct.abs() > 1.0 { "  <-- >1%" } else { "" };
        println!("  {date}  ours {o:>14}  ccusage {t:>14}  {pct:+6.2}%{flag}");
    }
    let pct = if b > 0 {
        (a - b) as f64 * 100.0 / b as f64
    } else {
        0.0
    };
    println!("  total       ours {a:>14}  ccusage {b:>14}  {pct:+6.2}%");

    let mut stmt = db.conn.prepare(
        "SELECT day, SUM(cost_api) FROM daily_rollup WHERE source='claude_code' GROUP BY day",
    )?;
    let ours_cost: BTreeMap<String, f64> = stmt
        .query_map([], |r| {
            Ok((date_from_day(r.get(0)?).to_string(), r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    println!("\nClaude Code vs ccusage (API cost, USD):");
    for (date, t) in &theirs_cost {
        let o = ours_cost.get(date).copied().unwrap_or(0.0);
        let pct = if *t > 0.0 { (o - t) * 100.0 / t } else { 0.0 };
        println!("  {date}  ours {o:>10.4}  ccusage {t:>10.4}  {pct:+6.2}%");
    }
    Ok(())
}
