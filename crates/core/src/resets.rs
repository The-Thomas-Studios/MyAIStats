//! Limit resets: saved ("banked") resets, extra usage, and the reset ledger.
//!
//! * Banked resets and extra usage come from Anthropic's usage endpoint (network opt-in, see
//!   `net::claude_usage`). They are stored only when they change, so polling once a minute does
//!   not grow the database.
//! * The reset ledger (`limit_reset`) is worked out from the history of limit snapshots of every
//!   tool: a window that drops sharply before its reset time was reset early. When a banked reset
//!   was spent at the same time (its `resets_left` went down), the reset is `banked`; otherwise it
//!   is `unscheduled` (a reset Anthropic or OpenAI granted). Windows that reach their reset time
//!   are `scheduled`.
//! * The value of an early reset is the share of the window it gave back (the percent used just
//!   before it) and that share of the window's spend at API prices.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const MIN: i64 = 60_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 86_400_000;

/// A drop of at least this many points, to at most half of the value before, is a reset.
const DROP_POINTS: f64 = 10.0;
/// Clock tolerance around a reset time.
const SLACK: i64 = 2 * MIN;
/// A banked reset counts for a drop when it was spent within this distance of it.
const BANKED_MATCH: i64 = 10 * MIN;
/// Setting key: snapshots up to this time (UTC ms) were already checked for resets.
pub const SCANNED_UNTIL: &str = "resets.scanned_until";

// ------------------------------------------------------------------------------------ types

/// Extra usage (pay-as-you-go beyond the plan) as Anthropic reports it. Money is in USD.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExtraUsage {
    pub is_enabled: bool,
    /// Monthly cap in USD.
    pub monthly_limit: Option<f64>,
    /// Spent this month in USD.
    pub used: Option<f64>,
    /// Percent of the monthly cap.
    pub utilization: Option<f64>,
    /// Numeric fields of the response's `spend` block, as `path → value`.
    #[serde(default)]
    pub spend: Vec<(String, f64)>,
}

/// One grant of saved resets.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Grant {
    pub label: String,
    pub resets_total: i64,
    pub resets_left: i64,
    pub starts_at: Option<i64>,
    pub ends_at: Option<i64>,
    /// Windows a reset clears (`5h`, `weekly`, …).
    pub clears: Vec<String>,
    pub paused: bool,
    pub usable_now: bool,
    /// Why it cannot be spent now, in Anthropic's words (`needs_limit`, `cooldown`, …).
    #[serde(default)]
    pub unavailable_reason: Option<String>,
}

impl Grant {
    /// Resets of this grant that are still there at `now`, whether or not they can be spent yet:
    /// Anthropic holds some until a limit is reached.
    pub fn saved(&self, now: i64) -> i64 {
        if self.paused || self.ends_at.is_some_and(|e| e <= now) {
            return 0;
        }
        self.resets_left.max(0)
    }

    /// A reset of this grant can be spent now.
    pub fn available(&self, eligible: bool) -> bool {
        eligible && self.usable_now && !self.paused && self.resets_left > 0
    }
}

/// The account's saved resets.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Banked {
    pub eligible: bool,
    pub ineligible_reason: Option<String>,
    pub grants: Vec<Grant>,
}

impl Banked {
    /// Resets that can be spent now.
    pub fn available(&self) -> i64 {
        self.grants
            .iter()
            .filter(|g| g.available(self.eligible))
            .map(|g| g.resets_left)
            .sum()
    }

    /// Resets the account still has at `now`, usable now or later.
    pub fn saved(&self, now: i64) -> i64 {
        self.grants.iter().map(|g| g.saved(now)).sum()
    }
}

/// Map an Anthropic window key to ours.
pub fn window_id(key: &str) -> String {
    match key.trim() {
        "five_hour" | "5h" | "session" => "5h".into(),
        "seven_day" | "weekly" | "weekly_all" | "week" => "weekly".into(),
        k => match k.strip_prefix("seven_day_") {
            Some(m) => format!("model_weekly:{m}"),
            None => k.to_string(),
        },
    }
}

// ---------------------------------------------------------------------------------- storage

fn last_extra(conn: &Connection, tool: &str) -> Result<Option<(i64, ExtraUsage)>> {
    Ok(conn
        .query_row(
            "SELECT observed_at, is_enabled, monthly_limit, used, utilization, spend
             FROM extra_usage WHERE tool = ?1 ORDER BY observed_at DESC LIMIT 1",
            [tool],
            |r| {
                let spend: Option<String> = r.get(5)?;
                Ok((
                    r.get(0)?,
                    ExtraUsage {
                        is_enabled: r.get(1)?,
                        monthly_limit: r.get(2)?,
                        used: r.get(3)?,
                        utilization: r.get(4)?,
                        spend: spend
                            .and_then(|s| serde_json::from_str(&s).ok())
                            .unwrap_or_default(),
                    },
                ))
            },
        )
        .optional()?)
}

/// Store extra usage when it changed (or once an hour, to keep the timeline current).
pub fn store_extra(conn: &Connection, tool: &str, at: i64, e: &ExtraUsage) -> Result<bool> {
    if let Some((last_at, last)) = last_extra(conn, tool)? {
        if &last == e && at - last_at < HOUR {
            return Ok(false);
        }
    }
    conn.execute(
        "INSERT OR REPLACE INTO extra_usage(tool, observed_at, is_enabled, monthly_limit, used, utilization, spend)
         VALUES(?1,?2,?3,?4,?5,?6,?7)",
        params![
            tool,
            at,
            e.is_enabled,
            e.monthly_limit,
            e.used,
            e.utilization,
            serde_json::to_string(&e.spend)?
        ],
    )?;
    Ok(true)
}

/// Latest extra usage of a tool.
pub fn extra(conn: &Connection, tool: &str) -> Result<Option<(i64, ExtraUsage)>> {
    last_extra(conn, tool)
}

/// Store the saved resets when they changed. Every change is kept: a lower `resets_left` is
/// how a spent reset is recognised.
pub fn store_banked(conn: &Connection, tool: &str, at: i64, b: &Banked) -> Result<bool> {
    let (last_at, last) = banked_at(conn, tool, i64::MAX)?.unwrap_or_default();
    if last_at > 0 && &last == b && at - last_at < HOUR {
        return Ok(false);
    }
    if last_at >= at {
        return Ok(false);
    }
    conn.execute(
        "INSERT INTO banked_state(tool, observed_at, eligible, reason, grants) VALUES(?1,?2,?3,?4,?5)",
        params![
            tool,
            at,
            b.eligible,
            b.ineligible_reason,
            serde_json::to_string(&b.grants)?
        ],
    )?;
    Ok(true)
}

/// Saved resets as last observed at or before `at`.
pub fn banked_at(conn: &Connection, tool: &str, at: i64) -> Result<Option<(i64, Banked)>> {
    Ok(conn
        .query_row(
            "SELECT observed_at, eligible, reason, grants FROM banked_state
             WHERE tool = ?1 AND observed_at <= ?2 ORDER BY observed_at DESC LIMIT 1",
            params![tool, at],
            |r| {
                let grants: String = r.get(3)?;
                Ok((
                    r.get(0)?,
                    Banked {
                        eligible: r.get(1)?,
                        ineligible_reason: r.get(2)?,
                        grants: serde_json::from_str(&grants).unwrap_or_default(),
                    },
                ))
            },
        )
        .optional()?)
}

/// Grant labels whose `resets_left` went down between `from` and `to`.
fn banked_spent_between(conn: &Connection, tool: &str, from: i64, to: i64) -> Result<Vec<String>> {
    let mut st = conn.prepare(
        "SELECT grants FROM banked_state WHERE tool = ?1 AND observed_at <= ?3
           AND observed_at >= coalesce((SELECT max(observed_at) FROM banked_state
                                         WHERE tool = ?1 AND observed_at <= ?2), ?2)
         ORDER BY observed_at",
    )?;
    let states: Vec<Vec<Grant>> = st
        .query_map(params![tool, from, to], |r| r.get::<_, String>(0))?
        .filter_map(|s| s.ok())
        .map(|s| serde_json::from_str(&s).unwrap_or_default())
        .collect();
    let mut out = Vec::new();
    for pair in states.windows(2) {
        for g in &pair[1] {
            let before = pair[0]
                .iter()
                .find(|p| p.label == g.label && p.starts_at == g.starts_at);
            if before.is_some_and(|p| g.resets_left < p.resets_left) && !out.contains(&g.label) {
                out.push(g.label.clone());
            }
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------------------- detection

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ResetKind {
    Scheduled,
    Unscheduled,
    Banked,
}

impl ResetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ResetKind::Scheduled => "scheduled",
            ResetKind::Unscheduled => "unscheduled",
            ResetKind::Banked => "banked",
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "unscheduled" => ResetKind::Unscheduled,
            "banked" => ResetKind::Banked,
            _ => ResetKind::Scheduled,
        }
    }
}

/// One reset of a limit window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Reset {
    pub tool: String,
    pub window: String,
    pub kind: ResetKind,
    /// When the window was reset (UTC ms).
    pub at: i64,
    /// Percent used just before: what an early reset gave back.
    pub used_before: Option<f64>,
    pub used_after: Option<f64>,
    /// When the window would have reset on its own.
    pub expected_at: Option<i64>,
    /// API-price value of the share of the window an early reset gave back (USD).
    pub value_usd: Option<f64>,
    /// Banked reset: the grant's label.
    pub label: Option<String>,
}

#[derive(Debug, Clone)]
struct Snap {
    at: i64,
    used: f64,
    resets_at: Option<i64>,
    minutes: Option<i64>,
}

/// API-price spend of `tool` between `from` and `to`.
fn spend(conn: &Connection, tool: &str, from: i64, to: i64) -> Result<f64> {
    Ok(conn.query_row(
        "SELECT coalesce(sum(coalesce(cost_api, cost_reported, 0)), 0) FROM usage_event
         WHERE source = ?1 AND ts >= ?2 AND ts < ?3",
        params![tool, from, to],
        |r| r.get(0),
    )?)
}

/// What an early reset of a window was worth: the share of the window's spend that `used`
/// percent stood for. `None` when the window had too little use to tell.
fn value_of(
    conn: &Connection,
    tool: &str,
    window: &str,
    prev: &Snap,
    at: i64,
) -> Result<Option<f64>> {
    if prev.used < 1.0 {
        return Ok(None);
    }
    let start = match (prev.resets_at, prev.minutes) {
        (Some(r), Some(m)) => r - m * MIN,
        (_, Some(m)) => at - m * MIN,
        _ => at - 5 * HOUR,
    };
    let cost = spend(conn, tool, start, at)?;
    if cost > 0.0 && prev.used >= 5.0 {
        return Ok(Some(cost));
    }
    // A young or quiet window says little: use the price of a percent in the last closed
    // windows of the same kind.
    let minutes = prev.minutes.unwrap_or(300);
    let mut st = conn.prepare(
        "SELECT expected_at, used_before FROM limit_reset
         WHERE tool = ?1 AND window = ?3 AND kind = 'scheduled' AND used_before >= 10
           AND expected_at < ?2
         ORDER BY expected_at DESC LIMIT 10",
    )?;
    let closed: Vec<(i64, f64)> = st
        .query_map(params![tool, at, window], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let (mut usd, mut pct) = (0.0, 0.0);
    for (end, used) in closed {
        usd += spend(conn, tool, end - minutes * MIN, end)?;
        pct += used;
    }
    Ok((usd > 0.0 && pct > 0.0).then_some(usd / pct * prev.used))
}

fn insert_reset(conn: &Connection, r: &Reset) -> Result<bool> {
    // One reset per window within a few minutes, however many origins reported it.
    let near: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM limit_reset WHERE tool = ?1 AND window = ?2 AND abs(at - ?3) < ?4)",
        params![r.tool, r.window, r.at, 10 * MIN],
        |x| x.get(0),
    )?;
    if near {
        return Ok(false);
    }
    conn.execute(
        "INSERT OR IGNORE INTO limit_reset(tool, window, kind, at, used_before, used_after, expected_at, value_usd, label)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            r.tool,
            r.window,
            r.kind.as_str(),
            r.at,
            r.used_before,
            r.used_after,
            r.expected_at,
            r.value_usd,
            r.label
        ],
    )?;
    Ok(true)
}

/// Classify the step from `prev` to `cur` of one window.
fn classify(
    conn: &Connection,
    tool: &str,
    window: &str,
    prev: &Snap,
    cur: &Snap,
) -> Result<Option<Reset>> {
    let dropped = prev.used - cur.used >= DROP_POINTS && cur.used <= prev.used / 2.0;
    let due = prev.resets_at.is_some_and(|r| cur.at >= r - SLACK);
    let moved_on = match (prev.resets_at, cur.resets_at) {
        (Some(a), Some(b)) => b > a + 10 * MIN,
        _ => false,
    };
    if due && (dropped || moved_on || prev.used > cur.used) {
        let r = prev.resets_at.unwrap_or(cur.at);
        return Ok(Some(Reset {
            tool: tool.into(),
            window: window.into(),
            kind: ResetKind::Scheduled,
            at: r,
            used_before: Some(prev.used),
            used_after: Some(cur.used),
            expected_at: Some(r),
            value_usd: None,
            label: None,
        }));
    }
    if !dropped || prev.resets_at.is_none() {
        return Ok(None);
    }
    // Reset before its time: a saved reset that was spent, or one granted by the provider.
    let spent = banked_spent_between(conn, tool, prev.at - BANKED_MATCH, cur.at + BANKED_MATCH)?;
    let kind = if spent.is_empty() {
        ResetKind::Unscheduled
    } else {
        ResetKind::Banked
    };
    Ok(Some(Reset {
        tool: tool.into(),
        window: window.into(),
        kind,
        at: cur.at,
        used_before: Some(prev.used),
        used_after: Some(cur.used),
        expected_at: prev.resets_at,
        value_usd: value_of(conn, tool, window, prev, cur.at)?,
        label: spent.into_iter().next(),
    }))
}

/// Check new limit snapshots for resets and store them. Returns the early (unscheduled and
/// banked) resets found, for notifications.
pub fn detect(conn: &Connection) -> Result<Vec<Reset>> {
    let since: i64 = conn
        .query_row(
            "SELECT value FROM setting WHERE key = ?1",
            [SCANNED_UNTIL],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let newest: Option<i64> = conn.query_row(
        "SELECT max(observed_at) FROM limit_snapshot WHERE is_estimate = 0",
        [],
        |r| r.get(0),
    )?;
    let Some(newest) = newest.filter(|n| *n > since) else {
        return Ok(Vec::new());
    };
    let keys: Vec<(String, String)> = conn
        .prepare(
            "SELECT DISTINCT tool, window FROM limit_snapshot
             WHERE observed_at > ?1 AND is_estimate = 0 AND used_percent IS NOT NULL",
        )?
        .query_map([since], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut early = Vec::new();
    let mut st = conn.prepare(
        "SELECT observed_at, max(used_percent), max(resets_at), max(window_minutes) FROM limit_snapshot
         WHERE tool = ?1 AND window = ?2 AND is_estimate = 0 AND used_percent IS NOT NULL
           AND observed_at >= coalesce((SELECT max(observed_at) FROM limit_snapshot
                WHERE tool = ?1 AND window = ?2 AND observed_at <= ?3 AND is_estimate = 0
                  AND used_percent IS NOT NULL), ?3)
         GROUP BY observed_at ORDER BY observed_at",
    )?;
    for (tool, window) in keys {
        let snaps: Vec<Snap> = st
            .query_map(params![tool, window, since], |r| {
                Ok(Snap {
                    at: r.get(0)?,
                    used: r.get(1)?,
                    resets_at: r.get(2)?,
                    minutes: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        for pair in snaps.windows(2) {
            if let Some(r) = classify(conn, &tool, &window, &pair[0], &pair[1])? {
                if insert_reset(conn, &r)? && r.kind != ResetKind::Scheduled {
                    early.push(r);
                }
            }
        }
    }
    conn.execute(
        "INSERT INTO setting(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![SCANNED_UNTIL, newest.to_string()],
    )?;
    Ok(early)
}

// --------------------------------------------------------------------------------- reading

fn row_to_reset(r: &rusqlite::Row) -> rusqlite::Result<Reset> {
    let kind: String = r.get(2)?;
    Ok(Reset {
        tool: r.get(0)?,
        window: r.get(1)?,
        kind: ResetKind::parse(&kind),
        at: r.get(3)?,
        used_before: r.get(4)?,
        used_after: r.get(5)?,
        expected_at: r.get(6)?,
        value_usd: r.get(7)?,
        label: r.get(8)?,
    })
}

/// Resets between `from` and `to`, newest first.
pub fn list(conn: &Connection, from: i64, to: i64, kind: Option<ResetKind>) -> Result<Vec<Reset>> {
    let mut st = conn.prepare(
        "SELECT tool, window, kind, at, used_before, used_after, expected_at, value_usd, label
         FROM limit_reset WHERE at >= ?1 AND at <= ?2 AND (?3 IS NULL OR kind = ?3)
         ORDER BY at DESC",
    )?;
    let rows = st
        .query_map(params![from, to, kind.map(|k| k.as_str())], row_to_reset)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// What early resets gave back over one period.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BonusTotal {
    pub resets: i64,
    pub banked: i64,
    pub unscheduled: i64,
    /// Sum of the window percent given back, per tool and window id.
    pub percent: Vec<(String, String, f64)>,
    /// API-price value in USD.
    pub value_usd: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Bonus {
    pub week: BonusTotal,
    pub month: BonusTotal,
    pub all: BonusTotal,
}

fn bonus_since(conn: &Connection, tool: Option<&str>, since: i64, now: i64) -> Result<BonusTotal> {
    let mut t = BonusTotal::default();
    let mut st = conn.prepare(
        "SELECT kind, tool, window, coalesce(used_before, 0), coalesce(value_usd, 0) FROM limit_reset
         WHERE kind IN ('banked', 'unscheduled') AND at >= ?1 AND at <= ?2 AND (?3 IS NULL OR tool = ?3)",
    )?;
    let rows = st.query_map(params![since, now, tool], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, f64>(3)?,
            r.get::<_, f64>(4)?,
        ))
    })?;
    for row in rows {
        let (kind, tool, window, pct, usd) = row?;
        t.resets += 1;
        if kind == "banked" {
            t.banked += 1;
        } else {
            t.unscheduled += 1;
        }
        match t
            .percent
            .iter_mut()
            .find(|(to, w, _)| *to == tool && *w == window)
        {
            Some(e) => e.2 += pct,
            None => t.percent.push((tool, window, pct)),
        }
        t.value_usd += usd;
    }
    t.percent.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    Ok(t)
}

/// Value of early resets over the last 7 days, 30 days and all time.
pub fn bonus(conn: &Connection, tool: Option<&str>, now: i64) -> Result<Bonus> {
    Ok(Bonus {
        week: bonus_since(conn, tool, now - 7 * DAY, now)?,
        month: bonus_since(conn, tool, now - 30 * DAY, now)?,
        all: bonus_since(conn, tool, i64::MIN, now)?,
    })
}

// ------------------------------------------------------------------------------- unused

/// How much of the windows that closed was never used.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Unused {
    pub tool: String,
    pub window: String,
    /// Windows that closed in the period (and had at least one observation).
    pub closed: i64,
    /// Average percent left unused when a window closed.
    pub avg_unused_pct: f64,
    /// Sum of unused percent ÷ 100: how many whole windows went unused.
    pub windows_lost: f64,
}

/// Unused share of the windows that closed between `from` and `now`, per tool and window.
/// A window is one cycle of the same reset time (to ten minutes); its use is the highest
/// percent observed in it.
pub fn unused(conn: &Connection, from: i64, now: i64) -> Result<Vec<Unused>> {
    let mut st = conn.prepare(
        "SELECT tool, window, count(*), avg(100 - peak), sum(100 - peak) / 100.0 FROM (
             SELECT tool, window, resets_at / 600000 AS cycle, max(min(used_percent, 100)) AS peak,
                    max(resets_at) AS ends
             FROM limit_snapshot
             WHERE is_estimate = 0 AND used_percent IS NOT NULL AND resets_at IS NOT NULL
               AND resets_at > ?1 AND resets_at <= ?2
             GROUP BY tool, window, cycle)
         GROUP BY tool, window ORDER BY tool, window",
    )?;
    let rows = st
        .query_map(params![from, now], |r| {
            Ok(Unused {
                tool: r.get(0)?,
                window: r.get(1)?,
                closed: r.get(2)?,
                avg_unused_pct: r.get(3)?,
                windows_lost: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

// ------------------------------------------------------------------------------- heatmap

/// Percent of a window used, by local weekday (0 = Monday) and hour.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LimitHeatmap {
    pub tool: String,
    pub window: String,
    /// `cells[dow][hour]`: sum of the window percent used in that hour over the period.
    pub cells: Vec<Vec<f64>>,
    pub max: f64,
    /// Weeks of history the sums cover.
    pub weeks: f64,
}

/// Where the limit goes: the rise of a window's percent between consecutive observations of
/// the same cycle, put in the local weekday and hour of the later one.
pub fn heatmap(
    conn: &Connection,
    tool: &str,
    window: &str,
    bucketer: &crate::tz::Bucketer,
    from: i64,
    now: i64,
) -> Result<LimitHeatmap> {
    let mut st = conn.prepare(
        "SELECT observed_at, max(used_percent), max(resets_at) FROM limit_snapshot
         WHERE tool = ?1 AND window = ?2 AND is_estimate = 0 AND used_percent IS NOT NULL
           AND observed_at >= ?3 AND observed_at <= ?4
         GROUP BY observed_at ORDER BY observed_at",
    )?;
    let pts: Vec<(i64, f64, Option<i64>)> = st
        .query_map(params![tool, window, from, now], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut cells = vec![vec![0.0; 24]; 7];
    for p in pts.windows(2) {
        let (a, b) = (&p[0], &p[1]);
        let same_cycle = match (a.2, b.2) {
            (Some(x), Some(y)) => (x - y).abs() < 10 * MIN,
            _ => b.0 - a.0 < 2 * HOUR,
        };
        let rise = b.1 - a.1;
        if same_cycle && rise > 0.0 {
            let (_, hour, dow) = bucketer.bucket(b.0);
            cells[dow as usize][hour as usize] += rise;
        }
    }
    let max = cells.iter().flatten().fold(0.0_f64, |m, v| m.max(*v));
    let span = pts.last().map_or(0, |l| l.0) - pts.first().map_or(0, |f| f.0);
    Ok(LimitHeatmap {
        tool: tool.into(),
        window: window.into(),
        cells,
        max,
        weeks: span as f64 / (7 * DAY) as f64,
    })
}

// --------------------------------------------------------------------------- extra usage

/// Extra usage this month and where it ends at the current pace.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExtraForecast {
    pub used: f64,
    pub monthly_limit: Option<f64>,
    /// Percent of the cap used.
    pub utilization: Option<f64>,
    /// Spend at month end at this month's pace (USD).
    pub projected: f64,
    /// `projected` as a percent of the cap.
    pub projected_pct: Option<f64>,
    /// First moment of next month (UTC ms).
    pub month_end: i64,
}

/// Month-end projection of extra usage: the pace between this month's first and latest
/// observation when they are a day apart, otherwise the spend so far spread over the elapsed
/// part of the month.
pub fn extra_forecast(
    conn: &Connection,
    tool: &str,
    bucketer: &crate::tz::Bucketer,
    now: i64,
) -> Result<Option<ExtraForecast>> {
    use chrono::Datelike;
    let Some((_, last)) = extra(conn, tool)? else {
        return Ok(None);
    };
    if !last.is_enabled {
        return Ok(None);
    }
    let used = last.used.unwrap_or(0.0);
    let today = crate::tz::date_from_day(bucketer.today(now));
    let first = today.with_day(1).unwrap_or(today);
    let next = first
        .checked_add_months(chrono::Months::new(1))
        .unwrap_or(first);
    let start = bucketer.day_start_ms(crate::tz::day_number(first));
    let end = bucketer.day_start_ms(crate::tz::day_number(next));
    let pts: Vec<(i64, f64)> = conn
        .prepare(
            "SELECT observed_at, used FROM extra_usage
             WHERE tool = ?1 AND observed_at >= ?2 AND observed_at <= ?3 AND used IS NOT NULL
             ORDER BY observed_at",
        )?
        .query_map(params![tool, start, now], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let rate = match (pts.first(), pts.last()) {
        (Some(a), Some(b)) if b.0 - a.0 >= DAY && b.1 >= a.1 => (b.1 - a.1) / (b.0 - a.0) as f64,
        _ if now > start => used / (now - start) as f64,
        _ => 0.0,
    };
    let projected = used + rate * (end - now).max(0) as f64;
    Ok(Some(ExtraForecast {
        used,
        monthly_limit: last.monthly_limit,
        utilization: last.utilization,
        projected,
        projected_pct: last
            .monthly_limit
            .filter(|l| *l > 0.0)
            .map(|l| projected / l * 100.0),
        month_end: end,
    }))
}

/// Value of early resets of `tool` between two moments (USD).
pub fn bonus_between(conn: &Connection, tool: &str, from: i64, to: i64) -> Result<f64> {
    Ok(conn.query_row(
        "SELECT coalesce(sum(value_usd), 0) FROM limit_reset
         WHERE tool = ?1 AND kind IN ('banked', 'unscheduled') AND at >= ?2 AND at < ?3",
        params![tool, from, to],
        |r| r.get(0),
    )?)
}

#[cfg(test)]
mod tests;
