//! Which plan would have been cheapest for the last 30 days: a subscription tier or paying
//! API prices. A tier fits when its limit capacity covers the busiest week seen in the limit
//! history (scaled from the plan that was in use).

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const DAY: i64 = 86_400_000;

/// Published tiers: name, USD a month, usage capacity relative to the entry tier.
/// Claude: Pro, Max 5x, Max 20x. Codex (ChatGPT): Plus, Pro $100 (5×), Pro $200 (20×).
pub fn tiers(tool: &str) -> &'static [(&'static str, f64, f64)] {
    match tool {
        "claude_code" => &[
            ("Pro", 20.0, 1.0),
            ("Max 5x", 100.0, 5.0),
            ("Max 20x", 200.0, 20.0),
        ],
        "codex" => &[
            ("Plus", 20.0, 1.0),
            ("Pro 5x", 100.0, 5.0),
            ("Pro 20x", 200.0, 20.0),
        ],
        _ => &[],
    }
}

/// Capacity of a plan name as tools and users write it (`max`, `Max 20x`, `plus`, `pro`…).
/// `price` tells Codex's two Pro tiers apart.
pub fn capacity_of(tool: &str, plan: &str, price: Option<f64>) -> Option<f64> {
    let p = plan.to_ascii_lowercase();
    match tool {
        "claude_code" => {
            if p.contains("20") {
                Some(20.0)
            } else if p.contains("max") || p.contains('5') {
                Some(5.0)
            } else if p.contains("pro") {
                Some(1.0)
            } else {
                None
            }
        }
        "codex" => {
            if p.contains("plus") {
                Some(1.0)
            } else if p.contains("pro") {
                if p.contains("20") || price.is_some_and(|x| x >= 150.0) {
                    Some(20.0)
                } else if p.contains('5') || price.is_some_and(|x| x > 0.0) {
                    Some(5.0)
                } else {
                    Some(20.0)
                }
            } else {
                None
            }
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlanOption {
    pub name: String,
    pub price: f64,
    pub capacity: f64,
    /// Covers the busiest week (`None`: not known without limit history).
    pub fits: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlanAdvice {
    pub tool: String,
    /// API-price cost of the last 30 days.
    pub api_cost: f64,
    pub current_plan: Option<String>,
    pub current_price: Option<f64>,
    /// Highest weekly-window percent in the last 30 days.
    pub peak_weekly: Option<f64>,
    /// The weekly window was full at least once: more was needed than it showed.
    pub capped: bool,
    /// Capacity the busiest week needed, in entry-tier units.
    pub needed: Option<f64>,
    pub options: Vec<PlanOption>,
    /// Cheapest choice that fits: a tier name, or `api`; `None` when it cannot be told.
    pub best: Option<String>,
    pub best_price: Option<f64>,
}

/// Advice for each tool with tiers and usage in the last 30 days.
pub fn advice(conn: &Connection, now: i64) -> Result<Vec<PlanAdvice>> {
    let from = now - 30 * DAY;
    let mut out = Vec::new();
    for tool in ["claude_code", "codex"] {
        let api_cost: f64 = conn.query_row(
            "SELECT coalesce(sum(cost_api), 0) FROM usage_event WHERE source = ?1 AND ts >= ?2 AND ts <= ?3",
            params![tool, from, now],
            |r| r.get(0),
        )?;
        if api_cost <= 0.0 {
            continue;
        }
        // The plan: the newest limit reading's, else the running subscription's.
        let snap_plan: Option<String> = conn
            .query_row(
                "SELECT plan FROM limit_snapshot WHERE tool = ?1 AND plan IS NOT NULL AND plan != ''
                 ORDER BY observed_at DESC LIMIT 1",
                [tool],
                |r| r.get(0),
            )
            .optional()?;
        let sub: Option<(String, f64)> = conn
            .query_row(
                "SELECT plan, monthly_price * 1.0 / max(period_months, 1) FROM subscription WHERE tool = ?1
                   AND (end_date IS NULL OR end_date >= date(?2 / 1000, 'unixepoch'))
                 ORDER BY coalesce(start_date, '') DESC LIMIT 1",
                params![tool, now],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        // A subscription named like a tier wins; otherwise the plan the limits report, priced
        // as its tier.
        let from_sub = sub.as_ref().and_then(|(p, price)| {
            capacity_of(tool, p, Some(*price)).map(|c| (p.clone(), *price, c))
        });
        let (current_plan, current_price, current_cap) = match from_sub {
            Some((p, price, c)) => (Some(p), Some(price), Some(c)),
            None => {
                let cap = snap_plan
                    .as_deref()
                    .and_then(|p| capacity_of(tool, p, None));
                let tier = cap.and_then(|c| tiers(tool).iter().find(|t| t.2 == c));
                let name = tier.map(|t| t.0.to_string()).or(snap_plan);
                (name, tier.map(|t| t.1), cap)
            }
        };
        let peak_weekly: Option<f64> = conn.query_row(
            "SELECT max(used_percent) FROM limit_snapshot
             WHERE tool = ?1 AND window = 'weekly' AND is_estimate = 0 AND observed_at >= ?2 AND observed_at <= ?3",
            params![tool, from, now],
            |r| r.get(0),
        )?;
        let capped = peak_weekly.is_some_and(|p| p >= 100.0);
        let needed = match (peak_weekly, current_cap) {
            (Some(p), Some(c)) => Some(p.min(100.0) / 100.0 * c),
            _ => None,
        };
        let options: Vec<PlanOption> = tiers(tool)
            .iter()
            .map(|(name, price, cap)| PlanOption {
                name: (*name).into(),
                price: *price,
                capacity: *cap,
                fits: needed.map(|n| if capped { *cap > n } else { *cap >= n }),
            })
            .collect();
        let (best, best_price) = if needed.is_some() {
            let plan = options
                .iter()
                .filter(|o| o.fits == Some(true))
                .min_by(|a, b| a.price.total_cmp(&b.price));
            match plan {
                Some(o) if o.price < api_cost => (Some(o.name.clone()), Some(o.price)),
                _ => (Some("api".to_string()), Some(api_cost)),
            }
        } else if options.iter().all(|o| api_cost < o.price) {
            // Cheaper than any tier whatever the capacity.
            (Some("api".to_string()), Some(api_cost))
        } else {
            (None, None)
        };
        out.push(PlanAdvice {
            tool: tool.into(),
            api_cost,
            current_plan,
            current_price,
            peak_weekly,
            capped,
            needed,
            options,
            best,
            best_price,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::model::{LimitSnapshot, UsageEvent};

    const NOW: i64 = 1_797_000_000_000;

    fn spend(source: &str, n: i64, cost: f64) -> UsageEvent {
        let mut e = UsageEvent::new(
            source,
            format!("{source}{n}"),
            "claude-sonnet-4-5",
            NOW - n * DAY,
        );
        e.tokens.output = (cost * 66_667.0) as i64;
        e
    }

    fn weekly(tool: &str, used: f64, plan: &str) -> LimitSnapshot {
        LimitSnapshot {
            tool: tool.into(),
            window: "weekly".into(),
            used_percent: Some(used),
            window_minutes: Some(10080),
            resets_at: Some(NOW + DAY),
            observed_at: NOW - 3 * DAY,
            is_estimate: false,
            origin: "test".into(),
            plan: Some(plan.into()),
        }
    }

    /// Events priced with the bundled price list (cost_api set).
    fn priced(events: &[UsageEvent]) -> Db {
        let mut db = Db::open_in_memory().unwrap();
        let b = crate::tz::Bucketer::from_name("UTC");
        let prices = crate::pricing::PriceBook::load_default();
        let tx = db.transaction().unwrap();
        let ctx = crate::db::RowCtx {
            bucketer: &b,
            prices: &prices,
            machine: "",
            file_id: None,
        };
        Db::upsert_events(&tx, events, &ctx).unwrap();
        tx.commit().unwrap();
        db
    }

    fn api_cost(db: &Db, tool: &str) -> f64 {
        db.conn
            .query_row(
                "SELECT sum(cost_api) FROM usage_event WHERE source = ?1",
                [tool],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn plan_names_map_to_tiers() {
        assert_eq!(capacity_of("claude_code", "max", None), Some(5.0));
        assert_eq!(capacity_of("claude_code", "Max 20x", None), Some(20.0));
        assert_eq!(capacity_of("claude_code", "pro", None), Some(1.0));
        assert_eq!(capacity_of("codex", "plus", None), Some(1.0));
        assert_eq!(capacity_of("codex", "Pro", Some(100.0)), Some(5.0));
        assert_eq!(capacity_of("codex", "pro", Some(200.0)), Some(20.0));
        assert_eq!(capacity_of("codex", "team", None), None);
    }

    #[test]
    fn busiest_week_picks_the_cheapest_tier_that_fits() {
        let events: Vec<UsageEvent> = (0..20).map(|i| spend("claude_code", i, 30.0)).collect();
        let mut db = priced(&events);
        let tx = db.transaction().unwrap();
        // On Max 5x the busiest week used 60 %: 3 Pro-units, so Max 5x is needed.
        Db::insert_limits(&tx, &[weekly("claude_code", 60.0, "max")]).unwrap();
        tx.commit().unwrap();
        let api = api_cost(&db, "claude_code");
        assert!(api > 100.0, "{api}");
        let a = advice(&db.conn, NOW).unwrap();
        assert_eq!(a.len(), 1);
        let c = &a[0];
        assert_eq!(c.current_plan.as_deref(), Some("Max 5x"));
        assert!((c.needed.unwrap() - 3.0).abs() < 1e-9);
        let fits: Vec<Option<bool>> = c.options.iter().map(|o| o.fits).collect();
        assert_eq!(fits, [Some(false), Some(true), Some(true)]);
        assert_eq!(c.best.as_deref(), Some("Max 5x"));
        assert_eq!(c.best_price, Some(100.0));
    }

    #[test]
    fn little_use_is_cheaper_at_api_prices_and_unknown_capacity_says_so() {
        let mut db = priced(&[spend("codex", 1, 0.1)]);
        let cost = api_cost(&db, "codex");
        assert!(cost > 0.0 && cost < 20.0, "{cost}");
        // No limit history: any tier costs more than the API, so the API wins.
        let a = advice(&db.conn, NOW).unwrap();
        assert_eq!(a[0].tool, "codex");
        assert_eq!(a[0].needed, None);
        assert_eq!(a[0].best.as_deref(), Some("api"));
        // A full week on Plus: Plus does not fit even if it is cheaper.
        let tx = db.transaction().unwrap();
        Db::insert_limits(&tx, &[weekly("codex", 100.0, "plus")]).unwrap();
        tx.commit().unwrap();
        let a = advice(&db.conn, NOW).unwrap();
        assert!(a[0].capped);
        assert_eq!(a[0].options[0].fits, Some(false));
        assert_eq!(a[0].best.as_deref(), Some("api"));
    }
}
