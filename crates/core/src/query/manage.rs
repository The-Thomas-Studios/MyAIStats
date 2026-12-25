//! Limits, budgets and subscriptions.

use anyhow::{bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{bucket_start, next_bucket, totals, CostMode, Filters, Granularity, Totals};
use chrono::NaiveDate;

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
    pub origin: String,
    pub plan: Option<String>,
    /// The account the window belongs to (see `accounts`), when known.
    pub account_id: Option<i64>,
    /// That account's name or email.
    pub account: Option<String>,
    /// The account of the tool's newest observation: the one signed in now.
    pub current: bool,
    /// Observations over the last 7 days, oldest first.
    pub history: Vec<LimitPoint>,
}

/// Days without use after which a tool's limits are hidden, unless it has an active subscription.
pub const LIMITS_IDLE_DAYS: i64 = 30;
/// Origin of limits read from Anthropic's usage endpoint.
pub const API_ORIGIN: &str = "claude_oauth";
/// An API observation younger than this wins over newer status-line values.
pub const API_FRESH_MS: i64 = 10 * 60_000;

/// Latest observation per tool and window of the account signed in now, as read from the tools
/// themselves. Tools not used in the last [`LIMITS_IDLE_DAYS`] days and without an active
/// subscription are left out.
pub fn limits(conn: &Connection, now_ms: i64) -> Result<Vec<LimitWindow>> {
    let mut out = limits_by_account(conn, now_ms)?;
    out.retain(|w| w.current);
    Ok(out)
}

/// [`limits`] for every account: the latest observation per tool, account and window. Accounts
/// other than the current one are left out when not seen for [`LIMITS_IDLE_DAYS`] days.
pub fn limits_by_account(conn: &Connection, now_ms: i64) -> Result<Vec<LimitWindow>> {
    let mut st = conn.prepare(
        "SELECT tool, window, used_percent, window_minutes, resets_at, observed_at, origin, plan,
                account_id, (SELECT COALESCE(a.name, a.email, a.org) FROM account a WHERE a.id = l.account_id)
         FROM limit_snapshot l
         WHERE is_estimate = 0
           AND (EXISTS (SELECT 1 FROM usage_event e WHERE e.source = l.tool AND e.ts >= ?1)
             OR EXISTS (SELECT 1 FROM subscription s WHERE s.tool = l.tool
                  AND (s.start_date IS NULL OR s.start_date <= ?2)
                  AND (s.end_date IS NULL OR s.end_date >= ?2)))
         ORDER BY tool, COALESCE(account_id, 0), window, observed_at DESC",
    )?;
    let since = now_ms - LIMITS_IDLE_DAYS * 86_400_000;
    let today = chrono::DateTime::from_timestamp_millis(now_ms)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let mut out: Vec<LimitWindow> = Vec::new();
    // Anthropic's own answer is the main source of Claude limits while it is fresh; otherwise
    // the newest observation of any origin (the status-line helper) is used.
    let fresh_api =
        |w: &LimitWindow| w.origin == API_ORIGIN && w.observed_at >= now_ms - API_FRESH_MS;
    let rows = st.query_map(params![since, today], |r| {
        Ok(LimitWindow {
            tool: r.get(0)?,
            window: r.get(1)?,
            used_percent: r.get(2)?,
            window_minutes: r.get(3)?,
            resets_at: r.get(4)?,
            observed_at: r.get(5)?,
            origin: r.get(6)?,
            plan: r.get(7)?,
            account_id: r.get(8)?,
            account: r.get(9)?,
            current: false,
            history: Vec::new(),
        })
    })?;
    for row in rows {
        let row = row?;
        match out.last_mut() {
            Some(last)
                if last.tool == row.tool
                    && last.account_id == row.account_id
                    && last.window == row.window =>
            {
                if fresh_api(&row) && !fresh_api(last) {
                    *last = row;
                }
            }
            _ => out.push(row),
        }
    }
    // A tool's windows from an older plan (e.g. a free plan's 30-day window after upgrading to
    // Plus) are no longer the user's limits: keep only the plan of the newest observation.
    let mut current_plan: std::collections::HashMap<(String, Option<i64>), (i64, String)> =
        std::collections::HashMap::new();
    for w in &out {
        if let Some(p) = &w.plan {
            let e = current_plan
                .entry((w.tool.clone(), w.account_id))
                .or_insert((w.observed_at, p.clone()));
            if w.observed_at > e.0 {
                *e = (w.observed_at, p.clone());
            }
        }
    }
    out.retain(
        |w| match (&w.plan, current_plan.get(&(w.tool.clone(), w.account_id))) {
            (Some(p), Some((_, cur))) => p == cur,
            _ => true,
        },
    );
    // The current account of a tool is the one of its newest observation; others are shown
    // only while seen in the last 30 days.
    let mut newest: std::collections::HashMap<String, (i64, Option<i64>)> =
        std::collections::HashMap::new();
    let mut seen: std::collections::HashMap<(String, Option<i64>), i64> =
        std::collections::HashMap::new();
    for w in &out {
        let e = newest
            .entry(w.tool.clone())
            .or_insert((w.observed_at, w.account_id));
        if w.observed_at > e.0 {
            *e = (w.observed_at, w.account_id);
        }
        let s = seen.entry((w.tool.clone(), w.account_id)).or_insert(0);
        *s = (*s).max(w.observed_at);
    }
    for w in &mut out {
        w.current = newest.get(&w.tool).map(|n| n.1) == Some(w.account_id);
    }
    out.retain(|w| w.current || seen[&(w.tool.clone(), w.account_id)] >= since);
    let mut hist = conn.prepare(
        "SELECT observed_at, used_percent FROM limit_snapshot
         WHERE tool = ?1 AND window = ?2 AND observed_at >= ?3 AND used_percent IS NOT NULL
           AND is_estimate = 0 AND account_id IS ?4
         ORDER BY observed_at",
    )?;
    for w in &mut out {
        w.history = hist
            .query_map(
                params![w.tool, w.window, now_ms - 7 * 86_400_000, w.account_id],
                |r| {
                    Ok(LimitPoint {
                        at: r.get(0)?,
                        used_percent: r.get(1)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<_>>()?;
        // A window whose reset time passed is back at zero.
        if let (Some(reset), Some(_)) = (w.resets_at, w.used_percent) {
            if reset <= now_ms {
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
    /// Price charged once per billing period. `0` is a free plan.
    #[serde(alias = "monthlyPrice")]
    pub price: f64,
    /// Billing period in months (1 monthly, 12 yearly, …).
    #[serde(default = "one")]
    pub period_months: u32,
    pub currency: String,
    /// ISO dates (YYYY-MM-DD). The start is the first charge; no end date = still active.
    #[ts(optional)]
    pub start_date: Option<String>,
    #[ts(optional)]
    pub end_date: Option<String>,
}

fn one() -> u32 {
    1
}

pub fn subscriptions(conn: &Connection) -> Result<Vec<Subscription>> {
    let mut st = conn.prepare(
        "SELECT id, tool, plan, monthly_price, period_months, currency, start_date, end_date FROM subscription ORDER BY tool, start_date, id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Subscription {
            id: r.get(0)?,
            tool: r.get(1)?,
            plan: r.get(2)?,
            price: r.get(3)?,
            period_months: r.get::<_, i64>(4)?.clamp(1, 120) as u32,
            currency: r.get(5)?,
            start_date: r.get(6)?,
            end_date: r.get(7)?,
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
    if s.tool.trim().is_empty() || !(s.price.is_finite() && s.price >= 0.0) {
        bail!("subscription needs a tool and a non-negative price");
    }
    if !(1..=120).contains(&s.period_months) {
        bail!("billing period must be 1 to 120 months");
    }
    valid_date(&s.start_date)?;
    valid_date(&s.end_date)?;
    if let (Some(a), Some(b)) = (&s.start_date, &s.end_date) {
        if b < a {
            bail!("the end date is before the start date");
        }
    }
    let cur = if s.currency.is_empty() {
        "USD"
    } else {
        s.currency.as_str()
    };
    match s.id {
        Some(id) => {
            conn.execute(
                "UPDATE subscription SET tool=?2, plan=?3, monthly_price=?4, currency=?5, start_date=?6, end_date=?7, period_months=?8 WHERE id=?1",
                params![id, s.tool, s.plan, s.price, cur, s.start_date, s.end_date, s.period_months],
            )?;
            Ok(id)
        }
        None => {
            conn.execute(
                "INSERT INTO subscription (tool, plan, monthly_price, currency, start_date, end_date, period_months) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![s.tool, s.plan, s.price, cur, s.start_date, s.end_date, s.period_months],
            )?;
            Ok(conn.last_insert_rowid())
        }
    }
}

pub fn delete_subscription(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM subscription WHERE id=?1", [id])?;
    Ok(())
}

/// Whether a plan runs today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PlanStatus {
    Active,
    Expired,
    Upcoming,
}

/// One billing period of a plan: charged on `charge_day`, covering `from_day..=to_day`
/// (cut at the plan's end and at today for the running period).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BillingCycle {
    pub charge_day: i64,
    pub from_day: i64,
    pub to_day: i64,
    /// Last day the period would cover in full.
    pub period_end_day: i64,
    /// The period that contains today.
    pub current: bool,
    pub price: f64,
    pub api_cost: f64,
    pub tokens: i64,
    pub requests: i64,
    /// api_cost / price; `None` for a free plan.
    pub multiple: Option<f64>,
    /// API-price value of the capacity early resets gave back in this period (USD).
    pub bonus_usd: f64,
}

/// What one plan was worth over its own billing periods.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlanValue {
    pub id: i64,
    pub status: PlanStatus,
    /// First and last local day counted (none for a plan that has not started).
    pub from_day: Option<i64>,
    pub to_day: Option<i64>,
    /// Next charge while the plan runs.
    pub next_charge_day: Option<i64>,
    /// Sum of the charges so far. Zero for a free plan.
    pub paid: f64,
    /// API-equivalent cost of the tool's usage in the plan's periods.
    pub api_cost: f64,
    /// api_cost / paid; `None` for a free plan or one with nothing paid yet.
    pub multiple: Option<f64>,
    /// Value of early resets in the plan's periods (USD).
    pub bonus_usd: f64,
    /// Newest first.
    pub cycles: Vec<BillingCycle>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SubscriptionValue {
    pub tool: String,
    /// At least one plan of this tool runs today.
    pub active: bool,
    /// Sum of all charges so far (currencies assumed USD-equivalent).
    pub paid: f64,
    /// API-equivalent cost of usage inside the plans' periods (overlaps counted once).
    pub api_cost: f64,
    /// api_cost / paid; `None` when nothing was paid (free plans only).
    pub multiple: Option<f64>,
    /// Value of the capacity early (saved and unscheduled) resets gave back while a plan ran.
    pub bonus_usd: f64,
    /// (api_cost + bonus_usd) / paid.
    pub multiple_with_bonus: Option<f64>,
    pub next_charge_day: Option<i64>,
    pub plans: Vec<PlanValue>,
}

fn day_of(iso: &str) -> Option<i64> {
    chrono::NaiveDate::parse_from_str(iso, "%Y-%m-%d")
        .ok()
        .map(crate::tz::day_number)
}

/// Day number `k` billing periods after `anchor` (day of month clamped to the month's end).
fn add_periods(anchor: NaiveDate, months: u32, k: u32) -> i64 {
    let d = anchor
        .checked_add_months(chrono::Months::new(months.saturating_mul(k)))
        .unwrap_or(NaiveDate::MAX);
    crate::tz::day_number(d)
}

/// "Your plan was worth N× its price", per billing period of each plan, whatever date range the
/// dashboard shows. A plan without a start date starts at the tool's first request; one
/// without an end date runs on and is charged again every period.
pub fn subscription_value(conn: &Connection, today: i64) -> Result<Vec<SubscriptionValue>> {
    let subs = subscriptions(conn)?;
    let mut tools: Vec<String> = subs.iter().map(|s| s.tool.clone()).collect();
    tools.sort();
    tools.dedup();
    let usage = |tool: &str, from: i64, to: i64| -> Result<Totals> {
        let f = Filters {
            sources: vec![tool.to_string()],
            from_day: Some(from),
            to_day: Some(to),
            ..Default::default()
        };
        totals(conn, &f, CostMode::Api)
    };
    // Days are taken in UTC here: a reset an hour from midnight may land in the next period.
    let bonus = |tool: &str, from: i64, to: i64| -> Result<f64> {
        crate::resets::bonus_between(conn, tool, from * 86_400_000, (to + 1) * 86_400_000)
    };
    let mut out = Vec::new();
    for tool in tools {
        let first: Option<i64> = conn
            .query_row(
                "SELECT min(day) FROM daily_rollup WHERE source = ?1",
                [&tool],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let mut plans = Vec::new();
        let mut spans: Vec<(i64, i64)> = Vec::new();
        for s in subs.iter().filter(|s| s.tool == tool) {
            let start = s
                .start_date
                .as_deref()
                .and_then(day_of)
                .or(first)
                .unwrap_or(today);
            let end = s.end_date.as_deref().and_then(day_of);
            let status = if start > today {
                PlanStatus::Upcoming
            } else if end.is_some_and(|e| e < today) {
                PlanStatus::Expired
            } else {
                PlanStatus::Active
            };
            let last = end.map_or(today, |e| e.min(today));
            let anchor = crate::tz::date_from_day(start);
            let mut cycles = Vec::new();
            let mut next_charge_day = (status == PlanStatus::Upcoming).then_some(start);
            if status != PlanStatus::Upcoming {
                for k in 0.. {
                    let charge = add_periods(anchor, s.period_months, k);
                    // The end date is the last day of service: no new charge on or after it.
                    let renews = k == 0 || end.is_none_or(|e| charge < e);
                    if charge > last || !renews {
                        if status == PlanStatus::Active && renews {
                            next_charge_day = Some(charge);
                        }
                        break;
                    }
                    let next = add_periods(anchor, s.period_months, k + 1);
                    let period_end = next - 1;
                    // The last paid period runs to the end date even when that is a charge day.
                    let to = if end.is_some_and(|e| next >= e) {
                        last
                    } else {
                        period_end.min(last)
                    };
                    let u = usage(&tool, charge, to)?;
                    let bonus = bonus(&tool, charge, to)?;
                    cycles.push(BillingCycle {
                        charge_day: charge,
                        from_day: charge,
                        to_day: to,
                        period_end_day: period_end,
                        current: (charge..=period_end).contains(&today),
                        price: s.price,
                        api_cost: u.cost,
                        tokens: u.tokens.total,
                        requests: u.events,
                        multiple: (s.price > 0.0).then_some(u.cost / s.price),
                        bonus_usd: bonus,
                    });
                }
                spans.push((start, last));
            }
            let paid: f64 = cycles.iter().map(|c| c.price).sum();
            let api_cost: f64 = cycles.iter().map(|c| c.api_cost).sum();
            let plan_bonus: f64 = cycles.iter().map(|c| c.bonus_usd).sum();
            cycles.reverse();
            plans.push(PlanValue {
                id: s.id.unwrap_or_default(),
                status,
                from_day: (status != PlanStatus::Upcoming).then_some(start),
                to_day: (status != PlanStatus::Upcoming).then_some(last),
                next_charge_day,
                paid,
                api_cost,
                multiple: (paid > 0.0).then_some(api_cost / paid),
                bonus_usd: plan_bonus,
                cycles,
            });
        }
        // Union of the plans' periods, so overlapping plans do not count usage twice.
        spans.sort();
        let mut merged: Vec<(i64, i64)> = Vec::new();
        for (a, b) in spans {
            match merged.last_mut() {
                Some(m) if a <= m.1 + 1 => m.1 = m.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        let mut api_cost = 0.0;
        let mut bonus_usd = 0.0;
        for (a, b) in &merged {
            api_cost += usage(&tool, *a, *b)?.cost;
            bonus_usd += bonus(&tool, *a, *b)?;
        }
        let paid: f64 = plans.iter().map(|p| p.paid).sum();
        out.push(SubscriptionValue {
            active: plans.iter().any(|p| p.status == PlanStatus::Active),
            paid,
            api_cost,
            multiple: (paid > 0.0).then_some(api_cost / paid),
            bonus_usd,
            multiple_with_bonus: (paid > 0.0).then_some((api_cost + bonus_usd) / paid),
            next_charge_day: plans
                .iter()
                .zip(subs.iter().filter(|s| s.tool == tool))
                .filter(|(_, s)| s.price > 0.0)
                .filter_map(|(p, _)| p.next_charge_day)
                .min(),
            plans,
            tool,
        });
    }
    Ok(out)
}
