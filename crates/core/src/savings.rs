//! Savings analysis (F2): what prompt caching saved, what cheaper models would cost on simple
//! requests, and the top recommendations with an estimated saving per month.
//!
//! Every figure is an API-equivalent estimate from the price list; quality is not taken into
//! account. A model without a price is never suggested.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{params_from_iter, types::Value as SqlValue, Connection};
use serde::Serialize;
use ts_rs::TS;

use crate::model::Tokens;
use crate::pricing::{self, Price, PriceBook};
use crate::query::{tag_list, Filters, Where};
use crate::settings::AppSettings;

/// Days per month for "$/month".
pub const MONTH_DAYS: f64 = 30.4375;
/// Hit rate a well-cached workload reaches; low hit rates are compared against it.
pub const GOOD_HIT_RATE: f64 = 0.8;
/// Below this hit rate a model gets a cache recommendation.
pub const LOW_HIT_RATE: f64 = 0.5;
/// Only workloads with at least this many prompt tokens in the range get a cache advice.
pub const MIN_PROMPT_TOKENS: i64 = 1_000_000;
/// 1-hour cache writes read fewer times than this (per written token) are "rarely read".
pub const RARE_READS: f64 = 2.0;
/// After /compact the context is assumed to shrink to this share of the window.
pub const COMPACT_TARGET: f64 = 0.1;
/// Context window assumed when the price list doesn't know it.
pub const DEFAULT_WINDOW: i64 = 200_000;

/// Models of one tier, oldest first. A cheaper suggestion is never an older generation.
const TIERS: &[&[&str]] = &[
    &[
        "claude-opus-4",
        "claude-opus-4-1",
        "claude-opus-4-5",
        "claude-opus-4-6",
        "claude-opus-4-7",
        "claude-opus-4-8",
        "claude-opus-5",
        "claude-opus-5-5",
    ],
    &[
        "claude-3-7-sonnet",
        "claude-sonnet-4",
        "claude-sonnet-4-5",
        "claude-sonnet-4-6",
        "claude-sonnet-5",
        "claude-sonnet-5-5",
    ],
    &["claude-3-5-haiku", "claude-haiku-4-5", "claude-haiku-5-5"],
    &["claude-fable-5", "claude-fable-5-1", "claude-fable-5-2"],
    &[
        "gpt-5", "gpt-5.1", "gpt-5.2", "gpt-5.4", "gpt-5.5", "gpt-5.6",
    ],
    &[
        "gpt-5-codex",
        "gpt-5.1-codex",
        "gpt-5.1-codex-max",
        "gpt-5.2-codex",
        "gpt-5.3-codex",
    ],
    &["gpt-5-mini", "gpt-5.1-codex-mini", "gpt-5.4-mini"],
    &["gpt-5-nano", "gpt-5.4-nano"],
    &["gpt-5-pro", "gpt-5.2-pro", "gpt-5.4-pro", "gpt-5.5-pro"],
    &[
        "gemini-2.5-pro",
        "gemini-3-pro-preview",
        "gemini-3.1-pro-preview",
    ],
    &[
        "gemini-2.5-flash",
        "gemini-3-flash-preview",
        "gemini-3.5-flash",
        "gemini-3.6-flash",
        "gemini-3.7-flash",
        "gemini-3.8-flash",
    ],
    &[
        "gemini-2.5-flash-lite",
        "gemini-3.1-flash-lite",
        "gemini-3.5-flash-lite",
    ],
];

/// The small model of each vendor (index into `TIERS`) for simple requests.
fn small_tier(model: &str) -> Option<usize> {
    let m = model.to_ascii_lowercase();
    if m.contains("claude") {
        Some(2)
    } else if m.starts_with("gpt") || m.starts_with("o3") || m.starts_with("o4") {
        Some(6)
    } else if m.starts_with("gemini") {
        Some(10)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RecKind {
    /// Few prompt tokens come from the cache.
    LowCacheHit,
    /// 1-hour cache writes are rarely read; 5-minute writes are cheaper.
    Rare1hCache,
    /// Fast mode costs a multiple of the normal rate.
    FastMode,
    /// Sessions kept a huge context instead of compacting.
    Compact,
    /// A cheaper model of the same tier is available.
    CheaperModel,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Recommendation {
    pub kind: RecKind,
    pub source: String,
    #[ts(optional)]
    pub model: Option<String>,
    #[ts(optional)]
    pub target: Option<String>,
    /// Estimated saving per month (USD).
    pub monthly: f64,
    /// Kind-specific figure: hit rate (0–1), reads per 1-hour write, fast share of the cost
    /// (0–1), number of sessions, or the cheaper model's share of the current cost (0–1).
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CacheRow {
    pub source: String,
    pub model: String,
    pub cache_read: i64,
    /// input + cache reads + cache writes.
    pub prompt: i64,
    pub hit_rate: f64,
    /// cache_read × (input price − cache read price); 0 when unpriced.
    pub saved: f64,
    pub priced: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CheaperRow {
    pub source: String,
    pub model: String,
    pub target: String,
    pub requests: i64,
    /// Cost of the simple requests at the current model's price.
    pub actual: f64,
    /// Their cost at the target's price.
    pub estimate: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Savings {
    /// Days in the range; monthly figures scale by `MONTH_DAYS / days`.
    pub days: i64,
    pub cache_saved: f64,
    #[ts(optional)]
    pub cache_hit_rate: Option<f64>,
    pub cache_rows: Vec<CacheRow>,
    pub simple_requests: i64,
    pub requests: i64,
    pub cheaper: Vec<CheaperRow>,
    pub cheaper_saved: f64,
    /// Top 5 by monthly saving.
    pub recommendations: Vec<Recommendation>,
    pub simple_max_output: i64,
    pub simple_max_prompt: i64,
}

/// Per-token rates at a price (base tier), from the same cost function the app bills with.
#[derive(Debug, Clone, Copy)]
struct Rates {
    input: f64,
    cache_read: f64,
    cache_write_5m: f64,
    cache_write_1h: f64,
}

fn rates(price: &Price, key: &str) -> Rates {
    let one = |t: Tokens| pricing::cost(price, key, &t, None) / 1000.0;
    Rates {
        input: one(Tokens {
            input: 1000,
            ..Default::default()
        }),
        cache_read: one(Tokens {
            cache_read: 1000,
            ..Default::default()
        }),
        cache_write_5m: one(Tokens {
            cache_write_5m: 1000,
            ..Default::default()
        }),
        cache_write_1h: one(Tokens {
            cache_write_1h: 1000,
            ..Default::default()
        }),
    }
}

/// Price of a model the user ran (any match the app bills with).
fn price_for(prices: &PriceBook, model: &str) -> Option<(String, Price)> {
    let r = prices.resolve(model)?;
    let p = prices.price_of(&r)?.clone();
    Some((r.key, p))
}

/// Price of a model we might suggest: it must be listed under its own name.
fn suggestable(prices: &PriceBook, model: &str) -> Option<(String, Price)> {
    let r = prices.resolve(model)?;
    if r.how == "fuzzy" {
        return None;
    }
    let p = prices.price_of(&r)?.clone();
    (p.input > 0.0 || p.output > 0.0).then_some((r.key, p))
}

/// Tier and position of a model in `TIERS`.
fn tier_of(model: &str) -> Option<(usize, usize)> {
    let m = pricing::normalize_model(model).replace('.', "-");
    TIERS.iter().enumerate().find_map(|(t, list)| {
        list.iter()
            .position(|x| x.replace('.', "-") == m)
            .map(|i| (t, i))
    })
}

/// Conditions on `usage_event` for the filters (tags included).
fn event_where(f: &Filters) -> Where {
    let mut w = Where::new(f, false, true);
    if !f.tags.is_empty() {
        let tags = tag_list(&f.tags);
        w = w.and(
            &format!(
                "EXISTS (SELECT 1 FROM session_tag st WHERE st.source = usage_event.source \
                 AND st.session_id = usage_event.session_id AND st.tag_id IN ({tags}))"
            ),
            [],
        );
    }
    w
}

fn tokens_at(r: &rusqlite::Row, at: usize) -> rusqlite::Result<Tokens> {
    let g =
        |i: usize| -> rusqlite::Result<i64> { Ok(r.get::<_, Option<i64>>(at + i)?.unwrap_or(0)) };
    Ok(Tokens {
        input: g(0)?,
        output: g(1)?,
        reasoning: g(2)?,
        cache_read: g(3)?,
        cache_write_5m: g(4)?,
        cache_write_1h: g(5)?,
    })
}

const TOKEN_SUMS: &str = "sum(input), sum(output), sum(reasoning), sum(cache_read), sum(cache_write_5m), sum(cache_write_1h)";

pub fn savings(
    conn: &Connection,
    f: &Filters,
    prices: &PriceBook,
    s: &AppSettings,
    today: i64,
) -> Result<Savings> {
    let w = Where::new(f, false, true);
    // Range length: the filter's dates, else from the first day with data to today.
    let first: Option<i64> = conn.query_row(
        &format!("SELECT min(day) FROM {} {}", w.from, w.sql),
        params_from_iter(w.params.iter()),
        |r| r.get(0),
    )?;
    let from = f.from_day.or(first).unwrap_or(today);
    let to = f.to_day.unwrap_or(today).max(from);
    let days = to - from + 1;
    let monthly = MONTH_DAYS / days as f64;

    // Totals per (source, model).
    let mut st = conn.prepare(&format!(
        "SELECT source, model, {TOKEN_SUMS}, sum(events) FROM {} {} GROUP BY source, model",
        w.from, w.sql
    ))?;
    let mut requests = 0i64;
    let groups: Vec<(String, String, Tokens)> = st
        .query_map(params_from_iter(w.params.iter()), |r| {
            Ok((
                (r.get(0)?, r.get(1)?, tokens_at(r, 2)?),
                r.get::<_, Option<i64>>(8)?.unwrap_or(0),
            ))
        })?
        .map(|x| {
            x.map(|(g, n)| {
                requests += n;
                g
            })
        })
        .collect::<rusqlite::Result<_>>()?;

    let mut recs: Vec<Recommendation> = Vec::new();
    let mut cache_rows = Vec::new();
    let (mut read_all, mut prompt_all, mut cache_saved) = (0i64, 0i64, 0.0);
    for (source, model, t) in &groups {
        let prompt = t.input + t.cache_read + t.cache_write_5m + t.cache_write_1h;
        read_all += t.cache_read;
        prompt_all += prompt;
        let price = price_for(prices, model);
        let hit = if prompt > 0 {
            t.cache_read as f64 / prompt as f64
        } else {
            0.0
        };
        let mut saved = 0.0;
        if let Some((key, p)) = &price {
            let r = rates(p, key);
            saved = t.cache_read as f64 * (r.input - r.cache_read).max(0.0);
            // Low hit rate: the missing share of prompt tokens read from the cache instead.
            if prompt >= MIN_PROMPT_TOKENS && hit < LOW_HIT_RATE && r.input > r.cache_read {
                let gain = (GOOD_HIT_RATE - hit) * prompt as f64 * (r.input - r.cache_read);
                recs.push(Recommendation {
                    kind: RecKind::LowCacheHit,
                    source: source.clone(),
                    model: Some(model.clone()),
                    target: None,
                    monthly: gain * monthly,
                    value: hit,
                });
            }
            // 1-hour writes that are rarely read: 5-minute writes cost less.
            if t.cache_write_1h > 0 && r.cache_write_1h > r.cache_write_5m {
                let reads = t.cache_read as f64 / (t.cache_write_5m + t.cache_write_1h) as f64;
                if reads < RARE_READS {
                    let gain = t.cache_write_1h as f64 * (r.cache_write_1h - r.cache_write_5m);
                    recs.push(Recommendation {
                        kind: RecKind::Rare1hCache,
                        source: source.clone(),
                        model: Some(model.clone()),
                        target: None,
                        monthly: gain * monthly,
                        value: reads,
                    });
                }
            }
            // A cheaper model of the same tier (never an older one, never unpriced).
            if let Some((tier, pos)) = tier_of(model) {
                let actual = pricing::cost(p, key, t, None);
                let best = TIERS[tier][pos + 1..]
                    .iter()
                    .filter_map(|c| {
                        suggestable(prices, c).map(|(k, cp)| (c, pricing::cost(&cp, &k, t, None)))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((c, cost)) = best {
                    if actual > 0.0 && cost < actual * 0.97 {
                        recs.push(Recommendation {
                            kind: RecKind::CheaperModel,
                            source: source.clone(),
                            model: Some(model.clone()),
                            target: Some(c.to_string()),
                            monthly: (actual - cost) * monthly,
                            value: cost / actual,
                        });
                    }
                }
            }
        }
        cache_rows.push(CacheRow {
            source: source.clone(),
            model: model.clone(),
            cache_read: t.cache_read,
            prompt,
            hit_rate: hit,
            saved,
            priced: price.is_some(),
        });
        cache_saved += saved;
    }
    cache_rows.sort_by(|a, b| b.saved.total_cmp(&a.saved).then(b.prompt.cmp(&a.prompt)));

    // Requests that matter for the advice, read with three filtered scans (a single grouped
    // pass over every request is slower: SQLite sorts all rows to group them).
    let ew = event_where(f);
    let max_out = s.savings_simple_output.max(1);
    let max_prompt = s.savings_simple_prompt.max(1);
    const PROMPT: &str = "(input + cache_read + cache_write_5m + cache_write_1h)";
    // Per model: context threshold (tokens), size after /compact, cache-read rate.
    let mut models: HashMap<String, (i64, i64, Option<Rates>)> = HashMap::new();
    for (_, model, _) in &groups {
        models.entry(model.clone()).or_insert_with(|| {
            let w = s
                .context_overrides
                .get(model)
                .copied()
                .or_else(|| prices.context_window(model))
                .unwrap_or(DEFAULT_WINDOW);
            (
                (w as f64 * s.context_warn_pct / 100.0) as i64,
                (w as f64 * COMPACT_TARGET) as i64,
                price_for(prices, model).map(|(k, p)| rates(&p, &k)),
            )
        });
    }

    let mut simple_by: HashMap<(String, String), (i64, Tokens)> = HashMap::new();
    let mut fast_by: HashMap<(String, String), Tokens> = HashMap::new();
    let mut simple_requests = 0i64;
    {
        let simple = ew.clone_with(
            &format!("output + reasoning <= ? AND {PROMPT} <= ?"),
            [SqlValue::Integer(max_out), SqlValue::Integer(max_prompt)],
        );
        let mut st = conn.prepare(&format!(
            "SELECT source, model, count(*), {TOKEN_SUMS} FROM usage_event {} GROUP BY source, model",
            simple.sql
        ))?;
        let mut q = st.query(params_from_iter(simple.params.iter()))?;
        while let Some(r) = q.next()? {
            let n: i64 = r.get(2)?;
            simple_requests += n;
            simple_by.insert((r.get(0)?, r.get(1)?), (n, tokens_at(r, 3)?));
        }
        // `is_fast = 1` matches the partial index `ix_event_fast`.
        let fast = ew.clone_with("is_fast = 1", []);
        let mut st = conn.prepare(&format!(
            "SELECT source, model, {TOKEN_SUMS} FROM usage_event INDEXED BY ix_event_fast {} GROUP BY source, model",
            fast.sql
        ))?;
        let mut q = st.query(params_from_iter(fast.params.iter()))?;
        while let Some(r) = q.next()? {
            fast_by.insert((r.get(0)?, r.get(1)?), tokens_at(r, 2)?);
        }
    }
    let mut compact: HashMap<String, (f64, HashSet<String>)> = HashMap::new();
    let floor = models.values().map(|m| m.0).min();
    if let Some(floor) = floor {
        let mut p = vec![SqlValue::Integer(floor)];
        let mut thr = String::from("CASE model");
        for (m, v) in &models {
            thr.push_str(" WHEN ? THEN ?");
            p.push(SqlValue::Text(m.clone()));
            p.push(SqlValue::Integer(v.0));
        }
        thr.push_str(" ELSE 0 END");
        let big = ew.clone_with(
            &format!(
                "source IN ('claude_code', 'codex') AND session_id IS NOT NULL
                 AND {PROMPT} > ? AND {PROMPT} > {thr}"
            ),
            p,
        );
        let mut st = conn.prepare(&format!(
            "SELECT source, model, session_id, count(*), sum{PROMPT} FROM usage_event {}
             GROUP BY source, model, session_id",
            big.sql
        ))?;
        let mut q = st.query(params_from_iter(big.params.iter()))?;
        while let Some(r) = q.next()? {
            let model: String = r.get(1)?;
            let Some((_, target, Some(rate))) = models.get(&model) else {
                continue;
            };
            let (n, sum): (i64, i64) = (r.get(3)?, r.get(4)?);
            let excess = (sum - n * target).max(0);
            if excess > 0 {
                let e = compact.entry(r.get(0)?).or_default();
                e.0 += excess as f64 * rate.cache_read;
                e.1.insert(r.get(2)?);
            }
        }
    }

    // Simple requests on the newest priced small model of the same vendor.
    let mut cheaper = Vec::new();
    for ((source, model), (n, t)) in simple_by {
        let Some((key, p)) = price_for(prices, &model) else {
            continue;
        };
        let Some(tier) = small_tier(&model) else {
            continue;
        };
        if tier_of(&model).is_some_and(|(t, _)| t == tier) {
            continue; // already the small model
        }
        let Some((target, tk, tp)) = TIERS[tier]
            .iter()
            .rev()
            .find_map(|c| suggestable(prices, c).map(|(k, p)| (c, k, p)))
        else {
            continue;
        };
        let actual = pricing::cost(&p, &key, &t, None);
        let estimate = pricing::cost(&tp, &tk, &t, None);
        if estimate < actual {
            cheaper.push(CheaperRow {
                source,
                model,
                target: target.to_string(),
                requests: n,
                actual,
                estimate,
            });
        }
    }
    cheaper.sort_by(|a, b| (b.actual - b.estimate).total_cmp(&(a.actual - a.estimate)));
    let cheaper_saved: f64 = cheaper.iter().map(|c| c.actual - c.estimate).sum();

    // Fast mode: the premium over the normal rate.
    let mut fast_by_source: HashMap<String, (f64, f64)> = HashMap::new();
    for ((source, model), t) in fast_by {
        let Some((key, p)) = price_for(prices, &model) else {
            continue;
        };
        let Some(mult) =
            pricing::fast_multiplier(&model).or_else(|| pricing::fast_multiplier(&key))
        else {
            continue;
        };
        let normal = pricing::cost(&p, &key, &t, None);
        let e = fast_by_source.entry(source).or_default();
        e.0 += normal * mult - normal;
        e.1 += normal * mult;
    }
    let source_cost: HashMap<String, f64> = {
        let mut m: HashMap<String, f64> = HashMap::new();
        for (source, model, t) in &groups {
            if let Some((k, p)) = price_for(prices, model) {
                *m.entry(source.clone()).or_default() += pricing::cost(&p, &k, t, None);
            }
        }
        m
    };
    for (source, (premium, fast_cost)) in fast_by_source {
        if premium > 0.0 {
            let total = source_cost.get(&source).copied().unwrap_or(0.0) + premium;
            recs.push(Recommendation {
                kind: RecKind::FastMode,
                source,
                model: None,
                target: None,
                monthly: premium * monthly,
                value: if total > 0.0 { fast_cost / total } else { 0.0 },
            });
        }
    }

    // Sessions that should have been compacted (Claude Code and Codex have /compact).
    for (source, (gain, sessions)) in compact {
        if gain > 0.0 {
            recs.push(Recommendation {
                kind: RecKind::Compact,
                source,
                model: None,
                target: None,
                monthly: gain * monthly,
                value: sessions.len() as f64,
            });
        }
    }

    recs.retain(|r| r.monthly >= 0.01);
    recs.sort_by(|a, b| b.monthly.total_cmp(&a.monthly));
    recs.truncate(5);
    Ok(Savings {
        days,
        cache_saved,
        cache_hit_rate: (prompt_all > 0).then(|| read_all as f64 / prompt_all as f64),
        cache_rows,
        simple_requests,
        requests,
        cheaper,
        cheaper_saved,
        recommendations: recs,
        simple_max_output: max_out,
        simple_max_prompt: max_prompt,
    })
}

#[cfg(test)]
mod tests;
