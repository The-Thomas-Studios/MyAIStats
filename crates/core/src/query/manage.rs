//! Limits, budgets and subscriptions.

use anyhow::{bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{bucket_start, next_bucket, totals, CostMode, Filters, Granularity};
use crate::tz::date_from_day;

// ------------------------------------------------------------------------------- limits

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LimitPoint {
    pub at: i64,
    pub used_percent: f64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LimitWindow {
    pub tool: String,
    /// `5h`, `weekly`, `model_weekly:<model>` or a tool-specific bucket id.
    pub window: String,
    pub used_percent: Option<f64>,
    pub window_minutes: Option<i64>,
    pub resets_at: Option<i64>,
    pub observed_at: i64,
    pub is_estimate: bool,
    pub origin: String,
    pub plan: Option<String>,
    /// Observations over the last 7 days, oldest first.
    pub history: Vec<LimitPoint>,
}

/// Latest observation per tool and window. Real observations win over estimates of the same
/// age or older.
pub fn limits(conn: &Connection, now_ms: i64) -> Result<Vec<LimitWindow>> {
    let mut st = conn.prepare(
        "SELECT tool, window, used_percent, window_minutes, resets_at, observed_at, is_estimate, origin, plan
         FROM limit_snapshot ORDER BY tool, window, is_estimate ASC, observed_at DESC",
    )?;
    let mut out: Vec<LimitWindow> = Vec::new();
    let rows = st.query_map([], |r| {
        Ok(LimitWindow {
            tool: r.get(0)?,
            window: r.get(1)?,
            used_percent: r.get(2)?,
            window_minutes: r.get(3)?,
            resets_at: r.get(4)?,
            observed_at: r.get(5)?,
            is_estimate: r.get::<_, i64>(6)? != 0,
            origin: r.get(7)?,
            plan: r.get(8)?,
            history: Vec::new(),
        })
    })?;
    for row in rows {
        let row = row?;
        match out.last_mut() {
            Some(last) if last.tool == row.tool && last.window == row.window => {
                // An estimate replaces a real value only when it is much newer (10 min).
                if !last.is_estimate
                    && row.is_estimate
                    && row.observed_at > last.observed_at + 600_000
                {
                    *last = row;
                }
            }
            _ => out.push(row),
        }
    }
    let mut hist = conn.prepare(
        "SELECT observed_at, used_percent FROM limit_snapshot
         WHERE tool = ?1 AND window = ?2 AND observed_at >= ?3 AND used_percent IS NOT NULL
         ORDER BY observed_at",
    )?;
    for w in &mut out {
        w.history = hist
            .query_map(params![w.tool, w.window, now_ms - 7 * 86_400_000], |r| {
                Ok(LimitPoint {
                    at: r.get(0)?,
                    used_percent: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        // A window whose reset time passed is back at zero.
        if let (Some(reset), Some(_)) = (w.resets_at, w.used_percent) {
            if reset <= now_ms && !w.is_estimate {
                w.used_percent = Some(0.0);
                w.resets_at = w.window_minutes.map(|m| {
                    let len = m * 60_000;
                    reset + ((now_ms - reset) / len + 1) * len
                });
            }
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------------------- budgets

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum BudgetPeriod {
    Daily,
    Weekly,
    Monthly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum BudgetKind {
    Usd,
    Tokens,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Budget {
    /// `None` when creating.
    #[ts(optional)]
    pub id: Option<i64>,
    pub period: BudgetPeriod,
    pub kind: BudgetKind,
    pub amount: f64,
    /// Source id, or `None` for all tools.
    #[ts(optional)]
    pub tool: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BudgetStatus {
    pub budget: Budget,
    pub from_day: i64,
    pub to_day: i64,
    pub used: f64,
    /// used / amount.
    pub fraction: f64,
    /// Linear projection to the end of the period.
    pub projected: f64,
}

fn period_str(p: BudgetPeriod) -> &'static str {
    match p {
        BudgetPeriod::Daily => "daily",
        BudgetPeriod::Weekly => "weekly",
        BudgetPeriod::Monthly => "monthly",
    }
}

pub fn budgets(conn: &Connection) -> Result<Vec<Budget>> {
    let mut st = conn.prepare("SELECT id, period, kind, amount, tool FROM budget ORDER BY id")?;
    let rows = st.query_map([], |r| {
        let period = match r.get::<_, String>(1)?.as_str() {
            "daily" => BudgetPeriod::Daily,
            "weekly" => BudgetPeriod::Weekly,
            _ => BudgetPeriod::Monthly,
        };
        let kind = if r.get::<_, String>(2)? == "tokens" {
            BudgetKind::Tokens
        } else {
            BudgetKind::Usd
        };
        Ok(Budget {
            id: r.get(0)?,
            period,
            kind,
            amount: r.get(3)?,
            tool: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn save_budget(conn: &Connection, b: &Budget) -> Result<i64> {
    if !(b.amount.is_finite() && b.amount > 0.0) {
        bail!("budget amount must be positive");
    }
    let kind = if b.kind == BudgetKind::Tokens {
        "tokens"
    } else {
        "usd"
    };
    let tool = b.tool.as_deref().filter(|t| !t.is_empty());
    match b.id {
        Some(id) => {
            conn.execute(
                "UPDATE budget SET period=?2, kind=?3, amount=?4, tool=?5 WHERE id=?1",
                params![id, period_str(b.period), kind, b.amount, tool],
            )?;
            Ok(id)
        }
        None => {
            conn.execute(
                "INSERT INTO budget (period, kind, amount, tool) VALUES (?1, ?2, ?3, ?4)",
                params![period_str(b.period), kind, b.amount, tool],
            )?;
            Ok(conn.last_insert_rowid())
        }
    }
}

pub fn delete_budget(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM budget WHERE id=?1", [id])?;
    Ok(())
}

/// Local day range of the current period.
pub fn period_range(p: BudgetPeriod, today: i64, week_starts_monday: bool) -> (i64, i64) {
    match p {
        BudgetPeriod::Daily => (today, today),
        BudgetPeriod::Weekly => {
            let a = bucket_start(today, Granularity::Week, week_starts_monday);
            (a, a + 6)
        }
        BudgetPeriod::Monthly => {
            let a = bucket_start(today, Granularity::Month, week_starts_monday);
            (a, next_bucket(a, Granularity::Month) - 1)
        }
    }
}

/// Spend against every budget. `day_fraction` is how much of today has passed (0..1).
pub fn budget_status(
    conn: &Connection,
    mode: CostMode,
    today: i64,
    week_starts_monday: bool,
    day_fraction: f64,
) -> Result<Vec<BudgetStatus>> {
    let mut out = Vec::new();
    for b in budgets(conn)? {
        let (from, to) = period_range(b.period, today, week_starts_monday);
        let f = Filters {
            from_day: Some(from),
            to_day: Some(today),
            sources: b.tool.iter().cloned().collect(),
            ..Default::default()
        };
        let t = totals(conn, &f, mode)?;
        let used = if b.kind == BudgetKind::Usd {
            t.cost
        } else {
            t.tokens.total as f64
        };
        let elapsed = (today - from) as f64 + day_fraction.clamp(0.01, 1.0);
        let length = (to - from + 1) as f64;
        out.push(BudgetStatus {
            from_day: from,
            to_day: to,
            used,
            fraction: used / b.amount,
            projected: used / elapsed * length,
            budget: b,
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------------------- subscriptions

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Subscription {
    #[ts(optional)]
    pub id: Option<i64>,
    /// Source id, e.g. `claude_code`.
    pub tool: String,
    pub plan: String,
    pub monthly_price: f64,
    pub currency: String,
    /// ISO dates (YYYY-MM-DD); `None` = open-ended.
    #[ts(optional)]
    pub start_date: Option<String>,
    #[ts(optional)]
    pub end_date: Option<String>,
}

pub fn subscriptions(conn: &Connection) -> Result<Vec<Subscription>> {
    let mut st = conn.prepare(
        "SELECT id, tool, plan, monthly_price, currency, start_date, end_date FROM subscription ORDER BY tool, id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Subscription {
            id: r.get(0)?,
            tool: r.get(1)?,
            plan: r.get(2)?,
            monthly_price: r.get(3)?,
            currency: r.get(4)?,
            start_date: r.get(5)?,
            end_date: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn valid_date(d: &Option<String>) -> Result<()> {
    if let Some(d) = d {
        if chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_err() {
            bail!("invalid date: {d}");
        }
    }
    Ok(())
}

pub fn save_subscription(conn: &Connection, s: &Subscription) -> Result<i64> {
    if s.tool.trim().is_empty() || !(s.monthly_price.is_finite() && s.monthly_price >= 0.0) {
        bail!("subscription needs a tool and a non-negative price");
    }
    valid_date(&s.start_date)?;
    valid_date(&s.end_date)?;
    let cur = if s.currency.is_empty() {
        "USD"
    } else {
        s.currency.as_str()
    };
    match s.id {
        Some(id) => {
            conn.execute(
                "UPDATE subscription SET tool=?2, plan=?3, monthly_price=?4, currency=?5, start_date=?6, end_date=?7 WHERE id=?1",
                params![id, s.tool, s.plan, s.monthly_price, cur, s.start_date, s.end_date],
            )?;
            Ok(id)
        }
        None => {
            conn.execute(
                "INSERT INTO subscription (tool, plan, monthly_price, currency, start_date, end_date) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![s.tool, s.plan, s.monthly_price, cur, s.start_date, s.end_date],
            )?;
            Ok(conn.last_insert_rowid())
        }
    }
}

pub fn delete_subscription(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM subscription WHERE id=?1", [id])?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SubscriptionValue {
    pub tool: String,
    /// Sum of active plans' monthly prices (in their currencies, assumed USD-equivalent).
    pub monthly_price: f64,
    /// API-equivalent cost of usage in the selected range.
    pub api_cost: f64,
    /// Months covered by the range (for the price comparison).
    pub months: f64,
    /// api_cost / (monthly_price × months).
    pub multiple: Option<f64>,
}

/// "Your plan was worth N× its price": API-equivalent value per subscribed tool.
pub fn subscription_value(
    conn: &Connection,
    f: &Filters,
    today: i64,
) -> Result<Vec<SubscriptionValue>> {
    let subs = subscriptions(conn)?;
    let mut tools: Vec<String> = subs.iter().map(|s| s.tool.clone()).collect();
    tools.sort();
    tools.dedup();
    let from = match f.from_day {
        Some(d) => d,
        None => conn
            .query_row("SELECT min(day) FROM daily_rollup", [], |r| {
                r.get::<_, Option<i64>>(0)
            })
            .optional()?
            .flatten()
            .unwrap_or(today),
    };
    let to = f.to_day.unwrap_or(today);
    let months = ((to - from + 1) as f64 / 30.4375).max(1.0 / 30.4375);
    let iso = |d: i64| date_from_day(d).format("%Y-%m-%d").to_string();
    let today_iso = iso(today);
    let mut out = Vec::new();
    for tool in tools {
        let monthly_price: f64 = subs
            .iter()
            .filter(|s| s.tool == tool)
            .filter(|s| {
                s.start_date
                    .as_deref()
                    .is_none_or(|d| d <= today_iso.as_str())
            })
            .filter(|s| {
                s.end_date
                    .as_deref()
                    .is_none_or(|d| d >= today_iso.as_str())
            })
            .map(|s| s.monthly_price)
            .sum();
        let mut tf = f.clone();
        tf.sources = vec![tool.clone()];
        let api_cost = totals(conn, &tf, CostMode::Api)?.cost;
        let paid = monthly_price * months;
        out.push(SubscriptionValue {
            tool,
            monthly_price,
            api_cost,
            months,
            multiple: (paid > 0.0).then(|| api_cost / paid),
        });
    }
    Ok(out)
}
