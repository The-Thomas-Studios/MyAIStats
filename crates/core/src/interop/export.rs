//! Export of the current selection in ccusage and Tokscale JSON shapes.
//!
//! Notes on fidelity:
//! - ccusage has no reasoning bucket in its model breakdowns, so reasoning is added to output
//!   (as ccusage itself reports Codex output). Token totals are unchanged.
//! - Tools other than Claude Code are written as `[tool] model`, the label ccusage uses for
//!   other agents' models in combined reports, so a re-import puts them back under their tool.
//! - Project paths are replaced by "Project A"-style names when hiding projects is on.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use rusqlite::{params_from_iter, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ts_rs::TS;

use crate::query::{CostMode, Filters, Where};
use crate::tz::date_from_day;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ExportFormat {
    CcusageDaily,
    CcusageMonthly,
    CcusageSession,
    TokscaleModels,
    TokscaleMonthly,
    TokscaleGraph,
}

impl ExportFormat {
    pub fn file_name(self) -> &'static str {
        match self {
            ExportFormat::CcusageDaily => "ccusage-daily.json",
            ExportFormat::CcusageMonthly => "ccusage-monthly.json",
            ExportFormat::CcusageSession => "ccusage-session.json",
            ExportFormat::TokscaleModels => "tokscale-models.json",
            ExportFormat::TokscaleMonthly => "tokscale-monthly.json",
            ExportFormat::TokscaleGraph => "tokscale-graph.json",
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Agg {
    input: i64,
    output: i64,
    reasoning: i64,
    cache_read: i64,
    cw5: i64,
    cw1h: i64,
    cost: f64,
    messages: i64,
}

impl Agg {
    fn add(&mut self, o: &Agg) {
        self.input += o.input;
        self.output += o.output;
        self.reasoning += o.reasoning;
        self.cache_read += o.cache_read;
        self.cw5 += o.cw5;
        self.cw1h += o.cw1h;
        self.cost += o.cost;
        self.messages += o.messages;
    }
    fn total(&self) -> i64 {
        self.input + self.output + self.reasoning + self.cache_read + self.cw5 + self.cw1h
    }
    fn ccusage(&self) -> serde_json::Map<String, Value> {
        let mut m = serde_json::Map::new();
        m.insert("inputTokens".into(), self.input.into());
        m.insert("outputTokens".into(), (self.output + self.reasoning).into());
        m.insert("cacheCreationTokens".into(), (self.cw5 + self.cw1h).into());
        m.insert("cacheReadTokens".into(), self.cache_read.into());
        m
    }
    fn tokscale(&self) -> serde_json::Map<String, Value> {
        let mut m = serde_json::Map::new();
        m.insert("input".into(), self.input.into());
        m.insert("output".into(), self.output.into());
        m.insert("cacheRead".into(), self.cache_read.into());
        m.insert("cacheWrite".into(), (self.cw5 + self.cw1h).into());
        m.insert("reasoning".into(), self.reasoning.into());
        m
    }
}

fn round(x: f64) -> f64 {
    (x * 1e9).round() / 1e9
}

/// `[tool] model` for tools other than Claude Code.
fn label(source: &str, model: &str) -> String {
    if source == crate::sources::claude_code::ID {
        model.to_string()
    } else {
        format!("[{source}] {model}")
    }
}

fn tokscale_client(source: &str) -> &str {
    match source {
        "claude_code" => "claude",
        "roo_code" => "roocode",
        "kilo_code" => "kilocode",
        "kilo_cli" => "kilo",
        s => s,
    }
}

/// Rollup rows of the selection, grouped by (day, source, model).
fn rollup(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
) -> Result<Vec<(i64, String, String, Agg)>> {
    let w = Where::new(f, false, true);
    let cost = mode.col();
    let sql = format!(
        "SELECT day, source, model, sum(input), sum(output), sum(reasoning), sum(cache_read),
            sum(cache_write_5m), sum(cache_write_1h), sum({cost}), sum(events)
         FROM {} {} GROUP BY day, source, model ORDER BY day, source, model",
        w.from, w.sql
    );
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(params_from_iter(w.params.iter()), |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            Agg {
                input: r.get(3)?,
                output: r.get(4)?,
                reasoning: r.get(5)?,
                cache_read: r.get(6)?,
                cw5: r.get(7)?,
                cw1h: r.get(8)?,
                cost: r.get(9)?,
                messages: r.get(10)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn date(day: i64) -> String {
    date_from_day(day).format("%Y-%m-%d").to_string()
}

fn month(day: i64) -> String {
    date_from_day(day).format("%Y-%m").to_string()
}

fn ccusage_breakdown(source: &str, model: &str, a: &Agg) -> Value {
    let mut m = a.ccusage();
    m.insert("modelName".into(), label(source, model).into());
    if a.cw1h > 0 {
        m.insert("cacheCreation1hTokens".into(), a.cw1h.into());
    }
    m.insert("cost".into(), round(a.cost).into());
    Value::Object(m)
}

/// ccusage `daily` / `monthly` from groups of `(period, source, model, agg)`.
fn ccusage_periods(
    key: &str,
    list_name: &str,
    groups: BTreeMap<String, Vec<(String, String, Agg)>>,
) -> Value {
    let mut items = Vec::new();
    let mut total = Agg::default();
    for (period, models) in groups {
        let mut sum = Agg::default();
        let mut breakdowns = Vec::new();
        let mut used = Vec::new();
        for (source, model, a) in &models {
            sum.add(a);
            breakdowns.push(ccusage_breakdown(source, model, a));
            used.push(Value::from(label(source, model)));
        }
        total.add(&sum);
        let mut m = sum.ccusage();
        m.insert(key.into(), period.into());
        m.insert("modelBreakdowns".into(), breakdowns.into());
        m.insert("modelsUsed".into(), used.into());
        m.insert("totalCost".into(), round(sum.cost).into());
        m.insert("totalTokens".into(), sum.total().into());
        items.push(Value::Object(m));
    }
    let mut t = total.ccusage();
    t.insert("totalCost".into(), round(total.cost).into());
    t.insert("totalTokens".into(), total.total().into());
    json!({ list_name: items, "totals": t })
}

fn group_by<K: Ord>(
    rows: Vec<(i64, String, String, Agg)>,
    key: impl Fn(i64) -> K,
) -> BTreeMap<K, Vec<(String, String, Agg)>> {
    let mut out: BTreeMap<K, BTreeMap<(String, String), Agg>> = BTreeMap::new();
    for (day, source, model, a) in rows {
        out.entry(key(day))
            .or_default()
            .entry((source, model))
            .or_default()
            .add(&a);
    }
    out.into_iter()
        .map(|(k, v)| (k, v.into_iter().map(|((s, m), a)| (s, m, a)).collect()))
        .collect()
}

fn ts_iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_default()
}

fn ccusage_sessions(
    conn: &Connection,
    f: &Filters,
    mode: CostMode,
    masks: Option<&HashMap<String, String>>,
) -> Result<Value> {
    let w = Where::new(f, true, true);
    let cost = mode.col();
    let sql = format!(
        "SELECT source, session_id, start_ts, end_ts, project_path, project_name, main_model, events,
            input, output, reasoning, cache_read, cache_write_5m, cache_write_1h, {cost}, machine
         FROM session {} ORDER BY end_ts",
        w.sql
    );
    let event_cost = match mode {
        CostMode::Api => "COALESCE(cost_api, 0)",
        CostMode::Reported => "COALESCE(cost_reported, 0)",
        CostMode::Best => "COALESCE(cost_reported, cost_api, 0)",
    };
    let mut per_model = conn.prepare(&format!(
        "SELECT model, sum(input), sum(output), sum(reasoning), sum(cache_read), sum(cache_write_5m),
            sum(cache_write_1h), sum({event_cost}), count(*)
         FROM usage_event WHERE source = ?1 AND session_id = ?2 GROUP BY model ORDER BY model"
    ))?;
    let mut st = conn.prepare(&sql)?;
    let mut rows = st.query(params_from_iter(w.params.iter()))?;
    let mut items = Vec::new();
    let mut total = Agg::default();
    while let Some(r) = rows.next()? {
        let source: String = r.get(0)?;
        let sid: String = r.get(1)?;
        let path: Option<String> = r.get(4)?;
        let name: Option<String> = r.get(5)?;
        let main_model: Option<String> = r.get(6)?;
        let sum = Agg {
            messages: r.get(7)?,
            input: r.get(8)?,
            output: r.get(9)?,
            reasoning: r.get(10)?,
            cache_read: r.get(11)?,
            cw5: r.get(12)?,
            cw1h: r.get(13)?,
            cost: r.get(14)?,
        };
        let machine: String = r.get(15)?;
        let mut models: Vec<(String, Agg)> = Vec::new();
        if machine != super::MACHINE {
            let list = per_model.query_map(rusqlite::params![source, sid], |m| {
                Ok((
                    m.get::<_, String>(0)?,
                    Agg {
                        input: m.get(1)?,
                        output: m.get(2)?,
                        reasoning: m.get(3)?,
                        cache_read: m.get(4)?,
                        cw5: m.get(5)?,
                        cw1h: m.get(6)?,
                        cost: m.get(7)?,
                        messages: m.get(8)?,
                    },
                ))
            })?;
            models = list.collect::<rusqlite::Result<_>>()?;
        }
        if models.is_empty() {
            models.push((main_model.unwrap_or_else(|| "unknown".into()), sum.clone()));
        }
        total.add(&sum);
        let project = match (masks, &name) {
            (Some(m), Some(n)) => m.get(n).cloned().unwrap_or_default(),
            (Some(_), None) => String::new(),
            (None, _) => path.unwrap_or_default(),
        };
        let mut m = sum.ccusage();
        m.insert("sessionId".into(), sid.into());
        m.insert("firstActivity".into(), ts_iso(r.get(2)?).into());
        m.insert("lastActivity".into(), ts_iso(r.get(3)?).into());
        m.insert("projectPath".into(), project.into());
        m.insert(
            "modelBreakdowns".into(),
            models
                .iter()
                .map(|(model, a)| ccusage_breakdown(&source, model, a))
                .collect::<Vec<_>>()
                .into(),
        );
        m.insert(
            "modelsUsed".into(),
            models
                .iter()
                .map(|(model, _)| Value::from(label(&source, model)))
                .collect::<Vec<_>>()
                .into(),
        );
        m.insert("totalCost".into(), round(sum.cost).into());
        m.insert("totalTokens".into(), sum.total().into());
        items.push(Value::Object(m));
    }
    let mut t = total.ccusage();
    t.insert("totalCost".into(), round(total.cost).into());
    t.insert("totalTokens".into(), total.total().into());
    Ok(json!({ "sessions": items, "totals": t }))
}

fn tokscale_models(rows: Vec<(i64, String, String, Agg)>) -> Value {
    let mut groups: BTreeMap<(String, String), Agg> = BTreeMap::new();
    for (_, source, model, a) in rows {
        groups.entry((source, model)).or_default().add(&a);
    }
    let mut total = Agg::default();
    let mut entries = Vec::new();
    for ((source, model), a) in &groups {
        total.add(a);
        let mut m = a.tokscale();
        m.insert("client".into(), tokscale_client(source).into());
        m.insert("mergedClients".into(), Value::Null);
        m.insert("model".into(), model.clone().into());
        m.insert(
            "provider".into(),
            crate::sources::infer_provider(model).into(),
        );
        m.insert("messageCount".into(), a.messages.into());
        m.insert("cost".into(), round(a.cost).into());
        entries.push((a.cost, Value::Object(m)));
    }
    // Tokscale lists the most expensive first.
    entries.sort_by(|a, b| b.0.total_cmp(&a.0));
    json!({
        "groupBy": "client,model",
        "entries": entries.into_iter().map(|e| e.1).collect::<Vec<_>>(),
        "totalInput": total.input,
        "totalOutput": total.output,
        "totalCacheRead": total.cache_read,
        "totalCacheWrite": total.cw5 + total.cw1h,
        "totalMessages": total.messages,
        "totalCost": round(total.cost),
        "processingTimeMs": 0,
        "undatedTokens": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "reasoning": 0 },
    })
}

fn tokscale_monthly(rows: Vec<(i64, String, String, Agg)>) -> Value {
    let mut groups: BTreeMap<String, (Agg, Vec<String>)> = BTreeMap::new();
    for (day, _, model, a) in rows {
        let g = groups.entry(month(day)).or_default();
        g.0.add(&a);
        if !g.1.contains(&model) {
            g.1.push(model);
        }
    }
    let mut total_cost = 0.0;
    let entries: Vec<Value> = groups
        .into_iter()
        .map(|(month, (a, models))| {
            total_cost += a.cost;
            let mut m = a.tokscale();
            m.insert("month".into(), month.into());
            m.insert("models".into(), models.into());
            m.insert("messageCount".into(), a.messages.into());
            m.insert("cost".into(), round(a.cost).into());
            Value::Object(m)
        })
        .collect();
    json!({ "entries": entries, "totalCost": round(total_cost), "processingTimeMs": 0 })
}

/// Contribution intensity 0–4 by quartiles of the active days' cost, as Tokscale draws it.
fn intensity(cost: f64, sorted: &[f64]) -> u8 {
    if cost <= 0.0 || sorted.is_empty() {
        return 0;
    }
    let q = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
    if cost >= q(0.75) {
        4
    } else if cost >= q(0.5) {
        3
    } else if cost >= q(0.25) {
        2
    } else {
        1
    }
}

fn tokscale_graph(rows: Vec<(i64, String, String, Agg)>, now_ms: i64) -> Value {
    let groups = group_by(rows, |d| d);
    let mut costs: Vec<f64> = groups
        .values()
        .map(|v| v.iter().map(|x| x.2.cost).sum::<f64>())
        .filter(|c| *c > 0.0)
        .collect();
    costs.sort_by(f64::total_cmp);
    let mut total = Agg::default();
    let mut clients: Vec<String> = Vec::new();
    let mut models: Vec<String> = Vec::new();
    let mut max_cost: f64 = 0.0;
    let mut years: BTreeMap<String, (i64, f64, String, String)> = BTreeMap::new();
    let mut contributions = Vec::new();
    for (day, list) in &groups {
        let mut sum = Agg::default();
        let mut cl = Vec::new();
        for (source, model, a) in list {
            sum.add(a);
            let client = tokscale_client(source).to_string();
            if !clients.contains(&client) {
                clients.push(client.clone());
            }
            if !models.contains(model) {
                models.push(model.clone());
            }
            cl.push(json!({
                "client": client,
                "modelId": model,
                "providerId": crate::sources::infer_provider(model),
                "tokens": Value::Object(a.tokscale()),
                "cost": round(a.cost),
                "messages": a.messages,
            }));
        }
        total.add(&sum);
        max_cost = max_cost.max(sum.cost);
        let d = date(*day);
        let y = years
            .entry(d[..4].to_string())
            .or_insert((0, 0.0, d.clone(), d.clone()));
        y.0 += sum.total();
        y.1 += sum.cost;
        y.3 = d.clone();
        contributions.push(json!({
            "date": d,
            "totals": { "tokens": sum.total(), "cost": round(sum.cost), "messages": sum.messages },
            "intensity": intensity(sum.cost, &costs),
            "tokenBreakdown": Value::Object(sum.tokscale()),
            "clients": cl,
        }));
    }
    let first = groups.keys().next().map(|d| date(*d)).unwrap_or_default();
    let last = groups
        .keys()
        .next_back()
        .map(|d| date(*d))
        .unwrap_or_default();
    let total_days = match (groups.keys().next(), groups.keys().next_back()) {
        (Some(a), Some(b)) => b - a + 1,
        _ => 0,
    };
    let active = groups.len() as i64;
    json!({
        "meta": {
            "generatedAt": ts_iso(now_ms),
            "version": env!("CARGO_PKG_VERSION"),
            "dateRange": { "start": first, "end": last },
        },
        "summary": {
            "totalTokens": total.total(),
            "totalCost": round(total.cost),
            "totalDays": total_days,
            "activeDays": active,
            "averagePerDay": if active > 0 { round(total.cost / active as f64) } else { 0.0 },
            "maxCostInSingleDay": round(max_cost),
            "clients": clients,
            "models": models,
        },
        "years": years.into_iter().map(|(y, (t, c, a, b))| json!({
            "year": y, "totalTokens": t, "totalCost": round(c), "range": { "start": a, "end": b },
        })).collect::<Vec<_>>(),
        "contributions": contributions,
    })
}

/// The selection in `fmt`, as pretty JSON text.
pub fn export(
    conn: &Connection,
    fmt: ExportFormat,
    f: &Filters,
    mode: CostMode,
    hide_projects: bool,
    now_ms: i64,
) -> Result<String> {
    let v = match fmt {
        ExportFormat::CcusageDaily => {
            ccusage_periods("date", "daily", group_by(rollup(conn, f, mode)?, date))
        }
        ExportFormat::CcusageMonthly => {
            ccusage_periods("month", "monthly", group_by(rollup(conn, f, mode)?, month))
        }
        ExportFormat::CcusageSession => {
            let masks = if hide_projects {
                Some(crate::data::project_masks(conn)?)
            } else {
                None
            };
            ccusage_sessions(conn, f, mode, masks.as_ref())?
        }
        ExportFormat::TokscaleModels => tokscale_models(rollup(conn, f, mode)?),
        ExportFormat::TokscaleMonthly => tokscale_monthly(rollup(conn, f, mode)?),
        ExportFormat::TokscaleGraph => tokscale_graph(rollup(conn, f, mode)?, now_ms),
    };
    Ok(serde_json::to_string_pretty(&v)?)
}
