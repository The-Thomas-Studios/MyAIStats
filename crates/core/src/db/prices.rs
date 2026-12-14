//! Price catalog and user overrides in MyAIStats' database.

use anyhow::Result;
use rusqlite::params;
use ts_rs::TS;

use super::Db;
use crate::pricing::{Price, PriceOrigin, Tier, ORIGIN_BUNDLED, ORIGIN_LITELLM};

/// A user-defined price, per token.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PriceOverride {
    pub model_key: String,
    pub price: Price,
    pub updated_at: i64,
}

impl Db {
    /// Replace the whole catalog (one origin at a time is kept: the newest download wins).
    pub fn replace_prices(
        &mut self,
        rows: &[(String, Price)],
        origin: PriceOrigin,
        fetched_at: i64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM price", [])?;
        {
            let mut ins = tx.prepare(
                "INSERT OR REPLACE INTO price(model_key, provider, input, output, cache_read, cache_write, cache_write_1h,
                    input_above_200k, output_above_200k, cache_read_above_200k, cache_write_above_200k,
                    cache_write_1h_above_200k, tier_threshold, fetched_at, origin, context_window)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            )?;
            for (k, p) in rows {
                let t = p.tier.clone().unwrap_or_default();
                ins.execute(params![
                    k,
                    p.provider,
                    p.input,
                    p.output,
                    p.cache_read,
                    p.cache_write,
                    p.cache_write_1h,
                    t.input,
                    t.output,
                    t.cache_read,
                    t.cache_write,
                    t.cache_write_1h,
                    p.tier.as_ref().map(|t| t.threshold),
                    fetched_at,
                    origin,
                    p.context_window
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The stored catalog with each row's origin.
    pub fn load_prices(&self) -> Result<Vec<(String, Price, PriceOrigin)>> {
        let mut st = self.conn.prepare(
            "SELECT model_key, provider, input, output, cache_read, cache_write, cache_write_1h,
                input_above_200k, output_above_200k, cache_read_above_200k, cache_write_above_200k,
                cache_write_1h_above_200k, tier_threshold, origin, context_window FROM price",
        )?;
        let rows = st.query_map([], |r| {
            let threshold: Option<i64> = r.get(12)?;
            let tier = threshold.map(|threshold| Tier {
                threshold,
                input: r.get(7).ok().flatten(),
                output: r.get(8).ok().flatten(),
                cache_read: r.get(9).ok().flatten(),
                cache_write: r.get(10).ok().flatten(),
                cache_write_1h: r.get(11).ok().flatten(),
            });
            let origin: String = r.get(13)?;
            Ok((
                r.get::<_, String>(0)?,
                Price {
                    provider: r.get(1)?,
                    input: r.get(2)?,
                    output: r.get(3)?,
                    cache_read: r.get(4)?,
                    cache_write: r.get(5)?,
                    cache_write_1h: r.get(6)?,
                    tier,
                    context_window: r.get(14)?,
                },
                if origin == ORIGIN_LITELLM {
                    ORIGIN_LITELLM
                } else {
                    ORIGIN_BUNDLED
                },
            ))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn price_overrides(&self) -> Result<Vec<PriceOverride>> {
        let mut st = self.conn.prepare(
            "SELECT model_key, provider, input, output, cache_read, cache_write, cache_write_1h, updated_at
             FROM price_override ORDER BY model_key",
        )?;
        let rows = st.query_map([], |r| {
            Ok(PriceOverride {
                model_key: r.get(0)?,
                price: Price {
                    provider: r.get(1)?,
                    input: r.get(2)?,
                    output: r.get(3)?,
                    cache_read: r.get(4)?,
                    cache_write: r.get(5)?,
                    cache_write_1h: r.get(6)?,
                    tier: None,
                    context_window: None,
                },
                updated_at: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn set_price_override(&self, model_key: &str, p: &Price) -> Result<()> {
        self.conn.execute(
            "INSERT INTO price_override(model_key, provider, input, output, cache_read, cache_write, cache_write_1h, updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(model_key) DO UPDATE SET provider=excluded.provider, input=excluded.input, output=excluded.output,
               cache_read=excluded.cache_read, cache_write=excluded.cache_write, cache_write_1h=excluded.cache_write_1h,
               updated_at=excluded.updated_at",
            params![
                model_key.trim().to_ascii_lowercase(),
                p.provider,
                p.input,
                p.output,
                p.cache_read,
                p.cache_write,
                p.cache_write_1h,
                chrono::Utc::now().timestamp_millis()
            ],
        )?;
        Ok(())
    }

    pub fn delete_price_override(&self, model_key: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM price_override WHERE model_key=?1",
            [model_key.trim().to_ascii_lowercase()],
        )?;
        Ok(())
    }
}
