//! Parsing of ccusage and Tokscale JSON. Fields are matched by name; unknown fields are ignored.
//!
//! Shapes follow ccusage's golden JSON snapshots (`rust/crates/ccusage/tests/snapshots`) and the
//! `serde` structs behind Tokscale's `--json` and `graph` output (`crates/tokscale-cli/src/main.rs`).
//! Session titles (Tokscale) are never read: they can contain prompt text.

use anyhow::{bail, Result};
use serde_json::{Map, Value};

use super::{AggRow, Kind, Origin, Parsed, UNKNOWN_TOOL};
use crate::pricing::{Price, Tier};
use crate::tz::{day_number, Bucketer};
use crate::util::parse_ts;

/// Options the user can set in the preview.
#[derive(Debug, Clone, Default)]
pub struct ParseOptions {
    /// Tool for rows whose file does not say which tool they belong to
    /// (single-tool ccusage reports such as `ccusage daily --json`).
    pub tool: Option<String>,
}

/// ccusage agent or Tokscale client name → MyAIStats source id.
pub fn tool_id(name: &str) -> String {
    let n = name.trim().to_ascii_lowercase();
    match n.as_str() {
        "claude" | "claude-code" | "claude_code" | "claudecode" => "claude_code",
        "cline" | "cline-vscode" => "cline",
        "cline-cli" | "cline_cli" => "cline_cli",
        "roo" | "roocode" | "roo-code" | "roo_code" => "roo_code",
        "kilocode" | "kilo-code" | "kilo_code" => "kilo_code",
        "kilo" | "kilo-cli" | "kilo_cli" => "kilo_cli",
        "copilot" | "copilot-cli" | "github-copilot" => "copilot",
        "factory" | "droid" => "droid",
        "qwen" | "qwen-code" => "qwen",
        "" | "all" | "unknown" => UNKNOWN_TOOL,
        _ => return n.replace(['-', ' '], "_"),
    }
    .to_string()
}

fn i(v: &Value, key: &str) -> i64 {
    match v.get(key) {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.round() as i64))
            .unwrap_or(0)
            .max(0),
        _ => 0,
    }
}

fn f(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64).filter(|x| x.is_finite())
}

fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|x| !x.is_empty())
}

fn date_day(s: &str) -> Option<i64> {
    chrono::NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d")
        .ok()
        .map(day_number)
}

fn month_day(s: &str) -> Option<i64> {
    chrono::NaiveDate::parse_from_str(&format!("{}-01", s.get(..7)?), "%Y-%m-%d")
        .ok()
        .map(day_number)
}

/// Split `[agent] model` (ccusage's label for models of non-Claude agents in combined reports).
fn split_agent(model: &str) -> (Option<&str>, &str) {
    if let Some(rest) = model.strip_prefix('[') {
        if let Some((agent, m)) = rest.split_once("] ") {
            return (Some(agent), m);
        }
    }
    (None, model)
}

/// Spread `total` over parts proportionally to `weights`; the parts add up to `total` exactly.
fn spread(total: f64, weights: &[i64]) -> Vec<f64> {
    let sum: i64 = weights.iter().sum();
    let n = weights.len();
    let mut out = Vec::with_capacity(n);
    let mut used = 0.0;
    for (k, w) in weights.iter().enumerate() {
        let part = if k + 1 == n {
            total - used
        } else if sum > 0 {
            total * (*w as f64) / (sum as f64)
        } else {
            total / n as f64
        };
        used += part;
        out.push(part);
    }
    out
}

pub fn parse(v: &Value, b: &Bucketer, opts: &ParseOptions) -> Result<Parsed> {
    let Some(obj) = v.as_object() else {
        bail!("unknown file: expected a JSON object");
    };
    if obj.contains_key("models") && !obj.contains_key("groupBy") && pricing_like(obj) {
        return tokscale_pricing(obj);
    }
    if obj.contains_key("contributions") {
        return tokscale_graph(obj);
    }
    if obj.contains_key("groupBy") {
        return tokscale_models(obj);
    }
    if let Some(Value::Array(entries)) = obj.get("entries") {
        if entries.iter().all(|e| e.get("month").is_some()) {
            return tokscale_monthly(obj, entries);
        }
    }
    if let Some(Value::Array(sessions)) = obj.get("sessions") {
        if sessions.iter().any(|x| x.get("client").is_some()) {
            return tokscale_sessions(obj, sessions, b);
        }
    }
    if obj.contains_key("weekly") {
        bail!("ccusage weekly reports are not supported: use daily, monthly or session");
    }
    ccusage(obj, b, opts)
}

// ---------------------------------------------------------------- ccusage

fn ccusage(obj: &Map<String, Value>, b: &Bucketer, opts: &ParseOptions) -> Result<Parsed> {
    let mut p = Parsed {
        origin: Some(Origin::Ccusage),
        ..Default::default()
    };
    let (kind, items): (Kind, Vec<&Value>) = if let Some(Value::Array(a)) = obj.get("daily") {
        p.format = "ccusage daily".into();
        (Kind::Daily, a.iter().collect())
    } else if let Some(Value::Array(a)) = obj.get("monthly") {
        p.format = "ccusage monthly".into();
        (Kind::Monthly, a.iter().collect())
    } else if let Some(Value::Array(a)) = obj.get("sessions").or_else(|| obj.get("session")) {
        p.format = "ccusage session".into();
        (Kind::Session, a.iter().collect())
    } else if let Some(Value::Object(projects)) = obj.get("projects") {
        p.format = "ccusage daily --instances".into();
        let mut items = Vec::new();
        for list in projects.values() {
            if let Value::Array(a) = list {
                items.extend(a.iter());
            }
        }
        let kind = if items.iter().any(|x| x.get("month").is_some()) {
            Kind::Monthly
        } else {
            Kind::Daily
        };
        (kind, items)
    } else {
        bail!("unknown file: not a ccusage or Tokscale JSON report");
    };
    // The project of each item in `--instances` output.
    let mut item_project: Vec<String> = Vec::new();
    if let Some(Value::Object(projects)) = obj.get("projects") {
        for (name, list) in projects {
            if let Value::Array(a) = list {
                for x in a {
                    item_project.push(s(x, "project").unwrap_or(name).to_string());
                }
            }
        }
    }
    let by_agent = items.iter().any(|x| x.get("agents").is_some());
    if by_agent {
        p.format.push_str(" --by-agent");
    }
    let codex_shape = items
        .iter()
        .any(|x| x.get("models").is_some_and(Value::is_object) && x.get("costUSD").is_some());
    let stated = codex_shape
        || items.iter().any(|x| {
            x.get("agent").is_some()
                || x.get("agents").is_some()
                || x.get("metadata").and_then(|m| m.get("agents")).is_some()
        });
    p.needs_tool = !stated;
    let fallback = opts
        .tool
        .as_deref()
        .map(tool_id)
        .unwrap_or_else(|| if codex_shape { "codex" } else { "claude_code" }.to_string());

    for (n, item) in items.iter().enumerate() {
        let project = item_project.get(n).cloned().unwrap_or_default();
        let ctx = Ctx {
            kind,
            item,
            project,
            fallback: &fallback,
            b,
        };
        if let Some(Value::Array(agents)) = item.get("agents") {
            for sub in agents {
                let agent = s(sub, "agent").map(tool_id);
                ccusage_item(&ctx, sub, agent, &mut p.rows);
            }
        } else {
            let agent = item_agent(item);
            ccusage_item(&ctx, item, agent, &mut p.rows);
        }
    }
    if let Some(t) = obj.get("totals") {
        p.file_tokens = t.get("totalTokens").and_then(Value::as_i64);
        p.file_cost = f(t, "totalCost").or_else(|| f(t, "costUSD"));
    }
    Ok(p)
}

/// The agent an item states, if exactly one.
fn item_agent(item: &Value) -> Option<String> {
    match s(item, "agent") {
        Some("all") | None => {}
        Some(a) => return Some(tool_id(a)),
    }
    let agents = item.get("metadata")?.get("agents")?.as_array()?;
    match agents.as_slice() {
        [one] => one.as_str().map(tool_id),
        _ => None,
    }
}

struct Ctx<'a> {
    kind: Kind,
    /// The top-level item: key, dates and project live here, also for `--by-agent` sub-items.
    item: &'a Value,
    project: String,
    fallback: &'a str,
    b: &'a Bucketer,
}

fn ccusage_item(ctx: &Ctx, part: &Value, agent: Option<String>, out: &mut Vec<AggRow>) {
    let item = ctx.item;
    let meta = item.get("metadata");
    let field = |k: &str| s(item, k).or_else(|| meta.and_then(|m| s(m, k)));
    let key = match ctx.kind {
        Kind::Daily => field("date").or_else(|| field("period")),
        Kind::Monthly => field("month").or_else(|| field("period")),
        _ => field("sessionId").or_else(|| field("period")),
    };
    let Some(key) = key else { return };
    let start_ts = field("firstActivity").and_then(parse_ts);
    let end_ts = field("lastActivity").and_then(parse_ts);
    let day = match ctx.kind {
        Kind::Daily => date_day(key),
        Kind::Monthly => month_day(key),
        _ => end_ts.or(start_ts).map(|ts| ctx.b.bucket(ts).0),
    };
    let project = field("projectPath")
        .or_else(|| field("directory"))
        .map(str::to_string)
        .unwrap_or_else(|| ctx.project.clone());
    let messages = i(part, "messageCount");
    // Agent of the whole item: stated, or (single-tool file) the fallback. A combined report
    // that does not split tools leaves it to each model's `[agent]` label.
    let combined = item.get("agent").is_some() || meta.and_then(|m| m.get("agents")).is_some();
    let item_tool = agent.clone().unwrap_or_else(|| {
        if combined {
            UNKNOWN_TOOL.to_string()
        } else {
            ctx.fallback.to_string()
        }
    });

    let base = AggRow {
        kind: Some(ctx.kind),
        key: key.to_string(),
        day,
        project_path: project,
        session_id: if ctx.kind == Kind::Session {
            key.to_string()
        } else {
            String::new()
        },
        start_ts,
        end_ts,
        ..Default::default()
    };
    let mut rows: Vec<AggRow> = Vec::new();
    if let Some(Value::Array(list)) = part.get("modelBreakdowns") {
        for m in list {
            let name = s(m, "modelName").unwrap_or("unknown");
            let (prefix, model) = split_agent(name);
            let source = prefix.map(tool_id).unwrap_or_else(|| item_tool.clone());
            let cw = i(m, "cacheCreationTokens");
            let cw1h = i(m, "cacheCreation1hTokens").min(cw);
            rows.push(AggRow {
                source,
                model: model.to_string(),
                input: i(m, "inputTokens"),
                output: i(m, "outputTokens"),
                cache_read: i(m, "cacheReadTokens"),
                cache_write_5m: cw - cw1h,
                cache_write_1h: cw1h,
                cost: f(m, "cost").unwrap_or(0.0),
                ..base.clone()
            });
        }
    } else if let Some(Value::Object(models)) = part.get("models") {
        // Codex shape: reasoning is part of output; cost is only given for the whole item.
        for (name, m) in models {
            let (prefix, model) = split_agent(name);
            let out_all = i(m, "outputTokens");
            let reasoning = i(m, "reasoningOutputTokens").min(out_all);
            rows.push(AggRow {
                source: prefix.map(tool_id).unwrap_or_else(|| item_tool.clone()),
                model: model.to_string(),
                input: i(m, "inputTokens"),
                output: out_all - reasoning,
                reasoning,
                cache_read: i(m, "cacheReadTokens"),
                cache_write_5m: i(m, "cacheCreationTokens"),
                ..base.clone()
            });
        }
        let cost = f(part, "costUSD")
            .or_else(|| f(part, "totalCost"))
            .unwrap_or(0.0);
        let weights: Vec<i64> = rows.iter().map(AggRow::tokens).collect();
        for (r, c) in rows.iter_mut().zip(spread(cost, &weights)) {
            r.cost = c;
        }
    }
    if rows.is_empty() {
        // No per-model split: one row for the item.
        let models: Vec<&str> = part
            .get("modelsUsed")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let model = match models.as_slice() {
            [one] => split_agent(one).1.to_string(),
            _ => "mixed".to_string(),
        };
        let out_all = i(part, "outputTokens");
        let reasoning = i(part, "reasoningOutputTokens").min(out_all);
        rows.push(AggRow {
            source: item_tool.clone(),
            model,
            input: i(part, "inputTokens"),
            output: out_all - reasoning,
            reasoning,
            cache_read: i(part, "cacheReadTokens"),
            cache_write_5m: i(part, "cacheCreationTokens"),
            cost: f(part, "totalCost")
                .or_else(|| f(part, "costUSD"))
                .unwrap_or(0.0),
            ..base.clone()
        });
    }
    // Some tools report a total above their listed buckets (Goose counts reasoning only in its
    // total). The rest is reasoning, as the Goose parser counts it, so totals stay exact.
    let listed: i64 = rows.iter().map(AggRow::tokens).sum();
    let stated = i(part, "totalTokens");
    if stated > listed {
        if let Some(r) = rows.iter_mut().max_by_key(|r| r.tokens()) {
            r.reasoning += stated - listed;
        }
    }
    // Messages are only known per item: give them to the largest row.
    if messages > 0 {
        if let Some(r) = rows.iter_mut().max_by_key(|r| r.tokens()) {
            r.messages = messages;
        }
    }
    merge_into(out, rows);
}

/// Append rows, adding up rows with the same identity (a model listed twice in one item).
fn merge_into(out: &mut Vec<AggRow>, rows: Vec<AggRow>) {
    for r in rows {
        if let Some(o) = out.iter_mut().rev().take(64).find(|o| {
            o.kind == r.kind
                && o.key == r.key
                && o.source == r.source
                && o.model == r.model
                && o.project_path == r.project_path
                && o.session_id == r.session_id
        }) {
            o.input += r.input;
            o.output += r.output;
            o.reasoning += r.reasoning;
            o.cache_read += r.cache_read;
            o.cache_write_5m += r.cache_write_5m;
            o.cache_write_1h += r.cache_write_1h;
            o.cost += r.cost;
            o.messages += r.messages;
        } else {
            out.push(r);
        }
    }
}

// ---------------------------------------------------------------- Tokscale

fn tokens_row(v: &Value) -> AggRow {
    let cw = i(v, "cacheWrite");
    let cw1h = i(v, "cacheWrite1h").min(cw);
    AggRow {
        input: i(v, "input"),
        output: i(v, "output"),
        reasoning: i(v, "reasoning"),
        cache_read: i(v, "cacheRead"),
        cache_write_5m: cw - cw1h,
        cache_write_1h: cw1h,
        ..Default::default()
    }
}

fn tokscale_graph(obj: &Map<String, Value>) -> Result<Parsed> {
    let mut p = Parsed {
        origin: Some(Origin::Tokscale),
        format: "tokscale graph".into(),
        ..Default::default()
    };
    let Some(Value::Array(days)) = obj.get("contributions") else {
        bail!("unknown file: `contributions` is not a list");
    };
    for d in days {
        let Some(date) = s(d, "date") else { continue };
        let Some(day) = date_day(date) else { continue };
        let mut rows = Vec::new();
        if let Some(Value::Array(clients)) = d.get("clients") {
            for c in clients {
                let t = c.get("tokens").map(tokens_row).unwrap_or_default();
                rows.push(AggRow {
                    kind: Some(Kind::Daily),
                    key: date.to_string(),
                    day: Some(day),
                    source: tool_id(s(c, "client").unwrap_or("")),
                    model: s(c, "modelId").unwrap_or("unknown").to_string(),
                    cost: f(c, "cost").unwrap_or(0.0),
                    messages: i(c, "messages"),
                    ..t
                });
            }
        }
        if rows.is_empty() {
            let t = d.get("tokenBreakdown").map(tokens_row).unwrap_or_default();
            let totals = d.get("totals");
            rows.push(AggRow {
                kind: Some(Kind::Daily),
                key: date.to_string(),
                day: Some(day),
                source: UNKNOWN_TOOL.into(),
                model: "mixed".into(),
                cost: totals.and_then(|t| f(t, "cost")).unwrap_or(0.0),
                messages: totals.map(|t| i(t, "messages")).unwrap_or(0),
                ..t
            });
        }
        merge_into(&mut p.rows, rows);
    }
    if let Some(sum) = obj.get("summary") {
        p.file_tokens = sum.get("totalTokens").and_then(Value::as_i64);
        p.file_cost = f(sum, "totalCost");
    }
    Ok(p)
}

fn tokscale_models(obj: &Map<String, Value>) -> Result<Parsed> {
    let group = obj
        .get("groupBy")
        .and_then(Value::as_str)
        .unwrap_or("model");
    let mut p = Parsed {
        origin: Some(Origin::Tokscale),
        format: format!("tokscale models --group-by {group}"),
        ..Default::default()
    };
    let Some(Value::Array(entries)) = obj.get("entries") else {
        bail!("unknown file: `entries` is not a list");
    };
    for e in entries {
        let t = tokens_row(e);
        let workspace = s(e, "workspaceLabel")
            .or_else(|| s(e, "workspaceKey"))
            .unwrap_or("");
        let session = s(e, "sessionId").unwrap_or("");
        let machine = s(e, "machine").unwrap_or("");
        let model = s(e, "model").unwrap_or("unknown");
        // Undated rows are keyed by their grouping so re-imports match.
        let key = format!("{group}|{workspace}|{session}|{machine}|{model}");
        merge_into(
            &mut p.rows,
            vec![AggRow {
                kind: Some(Kind::Undated),
                key,
                day: None,
                source: tool_id(s(e, "client").unwrap_or("")),
                model: model.to_string(),
                project_path: workspace.to_string(),
                session_id: session.to_string(),
                cost: f(e, "cost").unwrap_or(0.0),
                messages: i(e, "messageCount"),
                ..t
            }],
        );
    }
    let total = [
        "totalInput",
        "totalOutput",
        "totalCacheRead",
        "totalCacheWrite",
    ]
    .iter()
    .map(|k| obj.get(*k).and_then(Value::as_i64))
    .collect::<Option<Vec<_>>>();
    if let Some(t) = total {
        let reasoning: i64 = p.rows.iter().map(|r| r.reasoning).sum();
        p.file_tokens = Some(t.iter().sum::<i64>() + reasoning);
    }
    p.file_cost = obj.get("totalCost").and_then(Value::as_f64);
    Ok(p)
}

fn tokscale_monthly(obj: &Map<String, Value>, entries: &[Value]) -> Result<Parsed> {
    let mut p = Parsed {
        origin: Some(Origin::Tokscale),
        format: "tokscale monthly".into(),
        ..Default::default()
    };
    for e in entries {
        let Some(month) = s(e, "month") else { continue };
        let models: Vec<&str> = e
            .get("models")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let model = match models.as_slice() {
            [one] => one.to_string(),
            _ => "mixed".to_string(),
        };
        p.rows.push(AggRow {
            kind: Some(Kind::Monthly),
            key: month.to_string(),
            day: month_day(month),
            source: UNKNOWN_TOOL.into(),
            model,
            cost: f(e, "cost").unwrap_or(0.0),
            messages: i(e, "messageCount"),
            ..tokens_row(e)
        });
    }
    p.file_cost = obj.get("totalCost").and_then(Value::as_f64);
    Ok(p)
}

fn tokscale_sessions(obj: &Map<String, Value>, sessions: &[Value], b: &Bucketer) -> Result<Parsed> {
    let mut p = Parsed {
        origin: Some(Origin::Tokscale),
        format: "tokscale sessions".into(),
        ..Default::default()
    };
    for x in sessions {
        let Some(id) = s(x, "sessionId") else {
            continue;
        };
        let start = x
            .get("firstActiveMs")
            .and_then(Value::as_i64)
            .filter(|v| *v > 0);
        let end = x
            .get("lastActiveMs")
            .and_then(Value::as_i64)
            .filter(|v| *v > 0);
        let models: Vec<&str> = x
            .get("models")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let model = match models.as_slice() {
            [] => "unknown".to_string(),
            [one] => one.to_string(),
            _ => models[0].to_string(),
        };
        let project = s(x, "workspacePath")
            .or_else(|| s(x, "workspace"))
            .unwrap_or("");
        p.rows.push(AggRow {
            kind: Some(Kind::Session),
            key: id.to_string(),
            day: end.or(start).map(|ts| b.bucket(ts).0),
            source: tool_id(s(x, "client").unwrap_or("")),
            model,
            project_path: project.to_string(),
            session_id: id.to_string(),
            start_ts: start,
            end_ts: end,
            cost: f(x, "cost").unwrap_or(0.0),
            messages: i(x, "messageCount"),
            ..tokens_row(x)
        });
    }
    p.file_cost = obj.get("totalCost").and_then(Value::as_f64);
    Ok(p)
}

// ---------------------------------------------------------------- Tokscale custom pricing

const PRICE_KEYS: &[&str] = &[
    "input_cost_per_token",
    "input_cost_per_million_tokens",
    "output_cost_per_token",
    "output_cost_per_million_tokens",
];

fn pricing_like(obj: &Map<String, Value>) -> bool {
    match obj.get("models") {
        Some(Value::Object(m)) => m.values().any(|v| {
            v.as_object()
                .is_some_and(|o| PRICE_KEYS.iter().any(|k| o.contains_key(*k)))
        }),
        _ => obj.contains_key("provider_overrides"),
    }
}

/// A per-token rate: `<base>` (per token) or `<base>_per_million_tokens`, with an optional
/// suffix such as `_above_200k_tokens`.
fn rate(v: &Value, base: &str, suffix: &str) -> Option<f64> {
    if let Some(x) = f(v, &format!("{base}{suffix}")) {
        return Some(x);
    }
    let per_m = if let Some(stem) = base.strip_suffix("_per_token") {
        format!("{stem}_per_million_tokens{suffix}")
    } else {
        format!("{base}_per_million_tokens{suffix}")
    };
    f(v, &per_m).map(|x| x / 1_000_000.0)
}

fn tokscale_price(v: &Value) -> Option<Price> {
    let input = rate(v, "input_cost_per_token", "")?;
    let output = rate(v, "output_cost_per_token", "").unwrap_or(0.0);
    let mut tier = None;
    for (sfx, th) in [
        ("_above_128k_tokens", 128_000),
        ("_above_200k_tokens", 200_000),
        ("_above_256k_tokens", 256_000),
        ("_above_272k_tokens", 272_000),
    ] {
        let t = Tier {
            threshold: th,
            input: rate(v, "input_cost_per_token", sfx),
            output: rate(v, "output_cost_per_token", sfx),
            cache_read: rate(v, "cache_read_input_token_cost", sfx),
            cache_write: rate(v, "cache_creation_input_token_cost", sfx),
            cache_write_1h: rate(
                v,
                "cache_creation_input_token_cost",
                &format!("_above_1hr{sfx}"),
            ),
        };
        if t.input.is_some() || t.output.is_some() {
            tier = Some(t);
            break;
        }
    }
    Some(Price {
        provider: None,
        input,
        output,
        cache_read: rate(v, "cache_read_input_token_cost", ""),
        cache_write: rate(v, "cache_creation_input_token_cost", ""),
        cache_write_1h: rate(v, "cache_creation_input_token_cost", "_above_1hr"),
        tier,
        context_window: None,
    })
}

fn tokscale_pricing(obj: &Map<String, Value>) -> Result<Parsed> {
    let mut p = Parsed {
        origin: Some(Origin::Tokscale),
        format: "tokscale custom pricing".into(),
        ..Default::default()
    };
    if let Some(Value::Object(models)) = obj.get("models") {
        for (name, v) in models {
            if let Some(price) = tokscale_price(v) {
                p.prices.push((name.clone(), price));
            }
        }
    }
    if let Some(Value::Array(list)) = obj.get("provider_overrides") {
        for o in list {
            let (Some(provider), Some(model), Some(pricing)) =
                (s(o, "provider_id"), s(o, "model_id"), o.get("pricing"))
            else {
                continue;
            };
            if let Some(mut price) = tokscale_price(pricing) {
                price.provider = Some(provider.to_string());
                p.prices.push((format!("{provider}/{model}"), price));
            }
        }
    }
    if p.prices.is_empty() {
        bail!("the pricing file has no usable prices");
    }
    Ok(p)
}
