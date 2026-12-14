//! Price list download (the app's only default network request) and the price book lifecycle.
//!
//! * The catalog lives in the `price` table. On first run it is seeded from the bundled snapshot.
//! * When the setting `prices.download` is not `"false"` and the last download is older than
//!   24 h, the LiteLLM file is fetched again. A failed or implausible download keeps the
//!   previous catalog.

use std::time::Duration;
use ts_rs::TS;

use anyhow::{bail, Context, Result};
use serde::Serialize;

use super::{litellm, PriceBook, ORIGIN_BUNDLED, ORIGIN_LITELLM};
use crate::db::Db;

pub const SETTING_DOWNLOAD: &str = "prices.download";
pub const SETTING_FETCHED_AT: &str = "prices.fetched_at";
pub const SETTING_LAST_ERROR: &str = "prices.last_error";
pub const MAX_AGE_MS: i64 = 24 * 3600 * 1000;
/// A download with fewer chat models than this is treated as broken.
const MIN_MODELS: usize = 500;

#[derive(Debug, Clone, Serialize, PartialEq, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RefreshStatus {
    /// Download turned off in Settings.
    Disabled,
    /// The stored catalog is younger than 24 h.
    Fresh,
    Downloaded,
    /// The download failed; the previous catalog is kept.
    Failed,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct RefreshOutcome {
    pub status: RefreshStatus,
    pub models: usize,
    pub fetched_at: Option<i64>,
    pub error: Option<String>,
}

pub fn download_enabled(db: &Db) -> bool {
    db.get_setting(SETTING_DOWNLOAD).ok().flatten().as_deref() != Some("false")
}

/// Seed the catalog from the bundled snapshot when the table is empty.
pub fn ensure_seeded(db: &mut Db) -> Result<()> {
    let n: i64 = db
        .conn
        .query_row("SELECT count(*) FROM price", [], |r| r.get(0))?;
    if n == 0 {
        let rows = litellm::parse(litellm::BUNDLED)?;
        db.replace_prices(&rows, ORIGIN_BUNDLED, 0)?;
        return Ok(());
    }
    // Catalogs stored before context windows were kept (schema v2) get them from the bundled
    // snapshot; the next download replaces them anyway.
    let with_cw: i64 = db.conn.query_row(
        "SELECT count(*) FROM price WHERE context_window IS NOT NULL",
        [],
        |r| r.get(0),
    )?;
    if with_cw == 0 {
        let rows = litellm::parse(litellm::BUNDLED)?;
        let tx = db.conn.transaction()?;
        {
            let mut up = tx.prepare("UPDATE price SET context_window = ?2 WHERE model_key = ?1")?;
            for (k, p) in &rows {
                if let Some(cw) = p.context_window {
                    up.execute(rusqlite::params![k, cw])?;
                }
            }
        }
        tx.commit()?;
    }
    Ok(())
}

/// Catalog + overrides from the database.
pub fn load_book(db: &mut Db) -> Result<PriceBook> {
    ensure_seeded(db)?;
    let overrides = db
        .price_overrides()?
        .into_iter()
        .map(|o| (o.model_key, o.price))
        .collect();
    Ok(PriceBook::new(db.load_prices()?, overrides))
}

/// GET the LiteLLM price list (rustls, system proxy honoured, 30 s timeout).
pub fn download() -> Result<String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("MyAIStats/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let resp = client
        .get(litellm::PRICES_URL)
        .send()
        .context("price download failed")?;
    if !resp.status().is_success() {
        bail!("price download failed: HTTP {}", resp.status());
    }
    Ok(resp.text()?)
}

/// Download when due (or `force`). `fetch` is injectable for tests.
pub fn refresh_if_stale(
    db: &mut Db,
    now_ms: i64,
    force: bool,
    fetch: impl FnOnce() -> Result<String>,
) -> Result<RefreshOutcome> {
    ensure_seeded(db)?;
    let models = |db: &Db| -> usize {
        db.conn
            .query_row("SELECT count(*) FROM price", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0) as usize
    };
    let fetched_at = db
        .get_setting(SETTING_FETCHED_AT)?
        .and_then(|s| s.parse::<i64>().ok());
    if !download_enabled(db) {
        return Ok(RefreshOutcome {
            status: RefreshStatus::Disabled,
            models: models(db),
            fetched_at,
            error: None,
        });
    }
    if !force && fetched_at.is_some_and(|t| now_ms - t < MAX_AGE_MS) {
        return Ok(RefreshOutcome {
            status: RefreshStatus::Fresh,
            models: models(db),
            fetched_at,
            error: None,
        });
    }
    let result = fetch().and_then(|text| {
        let rows = litellm::parse(&text)?;
        if rows.len() < MIN_MODELS {
            bail!("price list has only {} models", rows.len());
        }
        Ok(rows)
    });
    match result {
        Ok(rows) => {
            db.replace_prices(&rows, ORIGIN_LITELLM, now_ms)?;
            db.set_setting(SETTING_FETCHED_AT, &now_ms.to_string())?;
            db.set_setting(SETTING_LAST_ERROR, "")?;
            Ok(RefreshOutcome {
                status: RefreshStatus::Downloaded,
                models: rows.len(),
                fetched_at: Some(now_ms),
                error: None,
            })
        }
        Err(e) => {
            let msg = format!("{e:#}");
            db.set_setting(SETTING_LAST_ERROR, &msg)?;
            Ok(RefreshOutcome {
                status: RefreshStatus::Failed,
                models: models(db),
                fetched_at,
                error: Some(msg),
            })
        }
    }
}
