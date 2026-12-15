//! Markdown and self-contained HTML renderings of a [`WeekReport`].

use std::fmt::Write as _;

use super::text::tr;
use super::{dow, WeekReport};
use crate::i18n;
use crate::query::CostMode;
use crate::settings::AppSettings;
use crate::tz::date_from_day;

fn iso(day: i64) -> String {
    date_from_day(day).format("%Y-%m-%d").to_string()
}

fn tokens(lang: &str, n: i64) -> String {
    i18n::compact(lang, n as f64)
}

fn money(s: &AppSettings, lang: &str, usd: f64) -> String {
    i18n::money(lang, &s.currency, s.currency_rate, usd)
}

/// "+12%", "−8%", "new" or "—".
pub(super) fn change(lang: &str, cur: f64, prev: f64) -> String {
    if prev <= 0.0 {
        return if cur > 0.0 {
            tr(lang, "new", &[])
        } else {
            "—".into()
        };
    }
    let p = ((cur / prev - 1.0) * 100.0).round() as i64;
    let sign = match p {
        p if p > 0 => "+",
        p if p < 0 => "−",
        _ => "±",
    };
    let space = if matches!(lang, "de" | "es") { " " } else { "" };
    format!("{sign}{}{space}%", p.abs())
}

fn mode_note(r: &WeekReport, lang: &str) -> String {
    tr(
        lang,
        match r.cost_mode {
            CostMode::Api => "mode_api",
            CostMode::Reported => "mode_reported",
            CostMode::Best => "mode_best",
        },
        &[],
    )
}

fn feature_name(f: &super::ReportFeature) -> String {
    match (f.pr, &f.branch) {
        (Some(pr), _) => format!("{} #{pr}", f.repo),
        (None, Some(b)) => format!("{} ({b})", f.repo),
        _ => f.repo.clone(),
    }
}

/// Highlight lines shared by both formats (plain text, not escaped).
fn highlights(r: &WeekReport, s: &AppSettings, lang: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(b) = &r.biggest_session {
        out.push(tr(
            lang,
            "biggest_session",
            &[
                ("tool", &i18n::tool_name(&b.source)),
                ("model", b.model.as_deref().unwrap_or("—")),
                (
                    "project",
                    &b.project
                        .clone()
                        .unwrap_or_else(|| tr(lang, "no_project", &[])),
                ),
                ("tokens", &tokens(lang, b.tokens)),
                ("cost", &money(s, lang, b.cost)),
                ("duration", &i18n::duration(lang, b.duration_ms)),
            ],
        ));
    }
    if let Some(f) = &r.feature {
        out.push(tr(
            lang,
            "feature",
            &[
                ("name", &feature_name(f)),
                ("cost", &money(s, lang, f.cost)),
                ("commits", &f.commits.to_string()),
            ],
        ));
    }
    match r.savings_monthly {
        Some(m) if m >= 0.01 => out.push(tr(lang, "savings", &[("amount", &money(s, lang, m))])),
        Some(_) => out.push(tr(lang, "no_savings", &[])),
        None => {}
    }
    if let Some(f) = &r.forecast {
        out.push(tr(
            lang,
            "forecast",
            &[
                ("expected", &money(s, lang, f.expected)),
                ("low", &money(s, lang, f.low)),
                ("high", &money(s, lang, f.high)),
            ],
        ));
    }
    if !r.achievements.is_empty() {
        let names: Vec<String> = r
            .achievements
            .iter()
            .map(|a| i18n::achievement_name(lang, a))
            .collect();
        out.push(tr(lang, "achievements", &[("list", &names.join(", "))]));
    }
    out
}

struct Row {
    label: String,
    cur: String,
    prev: String,
    change: String,
}

fn metric_rows(r: &WeekReport, s: &AppSettings, lang: &str) -> Vec<Row> {
    vec![
        Row {
            label: tr(lang, "tokens", &[]),
            cur: tokens(lang, r.tokens),
            prev: tokens(lang, r.prev_tokens),
            change: change(lang, r.tokens as f64, r.prev_tokens as f64),
        },
        Row {
            label: tr(lang, "cost", &[]),
            cur: money(s, lang, r.cost),
            prev: money(s, lang, r.prev_cost),
            change: change(lang, r.cost, r.prev_cost),
        },
        Row {
            label: tr(lang, "sessions", &[]),
            cur: r.sessions.to_string(),
            prev: r.prev_sessions.to_string(),
            change: change(lang, r.sessions as f64, r.prev_sessions as f64),
        },
        Row {
            label: tr(lang, "active_time", &[]),
            cur: i18n::duration(lang, r.active_ms),
            prev: i18n::duration(lang, r.prev_active_ms),
            change: change(lang, r.active_ms as f64, r.prev_active_ms as f64),
        },
    ]
}

fn item_label(kind: &str, id: &str) -> String {
    if kind == "tool" {
        i18n::tool_name(id)
    } else {
        id.to_string()
    }
}

fn md_cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

pub fn summary_line(r: &WeekReport, s: &AppSettings, lang: &str) -> String {
    tr(
        lang,
        "summary",
        &[
            ("tokens", &tokens(lang, r.tokens)),
            ("cost", &money(s, lang, r.cost)),
            ("change", &change(lang, r.cost, r.prev_cost)),
        ],
    )
}

/// The report as Markdown.
pub fn markdown(r: &WeekReport, s: &AppSettings, lang: &str) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# {}\n", tr(lang, "title", &[("week", &r.week)]));
    let _ = writeln!(
        o,
        "{}\n",
        tr(
            lang,
            "period",
            &[("from", &iso(r.from_day)), ("to", &iso(r.to_day))]
        )
    );
    if r.tokens == 0 && r.cost == 0.0 {
        let _ = writeln!(o, "{}\n", tr(lang, "no_data", &[]));
    }
    let _ = writeln!(
        o,
        "| {} | {} | {} | {} |\n|---|---:|---:|---:|",
        tr(lang, "metric", &[]),
        tr(lang, "this_week", &[]),
        tr(lang, "prev_week", &[]),
        tr(lang, "change", &[])
    );
    for row in metric_rows(r, s, lang) {
        let _ = writeln!(
            o,
            "| {} | {} | {} | {} |",
            row.label, row.cur, row.prev, row.change
        );
    }
    for (title, col, kind, items) in [
        ("top_tools", "col_tool", "tool", &r.tools),
        ("top_models", "col_model", "model", &r.models),
    ] {
        if items.is_empty() {
            continue;
        }
        let _ = writeln!(o, "\n## {}\n", tr(lang, title, &[]));
        let _ = writeln!(
            o,
            "| {} | {} | {} | {} |\n|---|---:|---:|---:|",
            tr(lang, col, &[]),
            tr(lang, "tokens", &[]),
            tr(lang, "cost", &[]),
            tr(lang, "change", &[])
        );
        for it in items {
            let _ = writeln!(
                o,
                "| {} | {} | {} | {} |",
                md_cell(&item_label(kind, &it.id)),
                tokens(lang, it.tokens),
                money(s, lang, it.cost),
                change(lang, it.tokens as f64, it.prev_tokens as f64)
            );
        }
    }
    let hl = highlights(r, s, lang);
    if !hl.is_empty() {
        let _ = writeln!(o, "\n## {}\n", tr(lang, "highlights", &[]));
        for h in hl {
            let _ = writeln!(o, "- {h}");
        }
    }
    let _ = writeln!(o, "\n_{} {}_", mode_note(r, lang), tr(lang, "footer", &[]));
    o
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Grouped bars: the week before (light) and this week, one group per day.
fn daily_svg(r: &WeekReport, lang: &str) -> String {
    let (w, h, pad_b, pad_t) = (560.0, 200.0, 26.0, 10.0);
    let max = r
        .daily_tokens
        .iter()
        .chain(r.prev_daily_tokens.iter())
        .copied()
        .max()
        .unwrap_or(0)
        .max(1) as f64;
    let group = w / 7.0;
    let bw = group * 0.3;
    let mut o = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="100%" role="img" aria-label="{}">"#,
        esc(&tr(lang, "daily_chart", &[]))
    );
    let base = h - pad_b;
    let _ = write!(
        o,
        r#"<line x1="0" y1="{base}" x2="{w}" y2="{base}" class="axis"/>"#
    );
    for i in 0..7 {
        let x = i as f64 * group + group * 0.18;
        for (k, (v, class)) in [(r.prev_daily_tokens[i], "prev"), (r.daily_tokens[i], "cur")]
            .into_iter()
            .enumerate()
        {
            let bh = (v as f64 / max) * (base - pad_t);
            let bx = x + k as f64 * (bw + 4.0);
            let _ = write!(
                o,
                r#"<rect x="{bx:.1}" y="{:.1}" width="{bw:.1}" height="{bh:.1}" rx="3" class="{class}"><title>{}</title></rect>"#,
                base - bh,
                esc(&tokens(lang, v))
            );
        }
        let label = tr(lang, &format!("d{}", dow(r.from_day + i as i64)), &[]);
        let _ = write!(
            o,
            r#"<text x="{:.1}" y="{}" class="lbl">{}</text>"#,
            i as f64 * group + group / 2.0,
            h - 8.0,
            esc(&label)
        );
    }
    o.push_str("</svg>");
    o
}

/// Horizontal bars of the top items' tokens.
fn bars_svg(items: &[super::ReportItem], kind: &str, lang: &str) -> String {
    let row = 30.0;
    let w = 560.0;
    let h = row * items.len() as f64;
    let max = items.iter().map(|i| i.tokens).max().unwrap_or(1).max(1) as f64;
    let mut o = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="100%" role="img">"#
    );
    for (i, it) in items.iter().enumerate() {
        let y = i as f64 * row;
        let bw = (it.tokens as f64 / max) * 300.0;
        let _ = write!(
            o,
            r#"<text x="0" y="{:.1}" class="name">{}</text><rect x="180" y="{:.1}" width="{bw:.1}" height="14" rx="4" class="cur"/><text x="{:.1}" y="{:.1}" class="val">{}</text>"#,
            y + 18.0,
            esc(&item_label(kind, &it.id)),
            y + 7.0,
            180.0 + bw + 8.0,
            y + 18.0,
            esc(&tokens(lang, it.tokens))
        );
    }
    o.push_str("</svg>");
    o
}

const CSS: &str = r#"
:root,:root.light{--bg:#f7f7fb;--card:#fff;--fg:#17171f;--fg2:#5b5b6b;--line:#e4e4ee;--accent:#6d56f5;--prev:#cfc8fb;--good:#0a8a52;--warn:#a86200}
@media (prefers-color-scheme:dark){:root:not(.light){--bg:#0d0d12;--card:#16161e;--fg:#ececf3;--fg2:#9a9aac;--line:#2a2a36;--accent:#b9a8ff;--prev:#4a4370;--good:#3ccf8e;--warn:#f0b45a}}
:root.dark{--bg:#0d0d12;--card:#16161e;--fg:#ececf3;--fg2:#9a9aac;--line:#2a2a36;--accent:#b9a8ff;--prev:#4a4370;--good:#3ccf8e;--warn:#f0b45a}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--fg);font:15px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif}
main{max-width:760px;margin:0 auto;padding:32px 20px 48px}h1{font-size:26px;margin:0 0 4px;letter-spacing:-.01em}h2{font-size:17px;margin:0 0 12px}
.sub{color:var(--fg2);margin:0 0 24px}.card{background:var(--card);border:1px solid var(--line);border-radius:16px;padding:18px 20px;margin:0 0 16px}
table{width:100%;border-collapse:collapse}th,td{padding:8px 6px;border-bottom:1px solid var(--line);text-align:right;font-variant-numeric:tabular-nums}
th:first-child,td:first-child{text-align:left}th{color:var(--fg2);font-weight:500;font-size:13px}tr:last-child td{border-bottom:0}
.up{color:var(--warn)}.down{color:var(--good)}ul{margin:0;padding-left:18px}li{margin:4px 0}
svg .cur{fill:var(--accent)}svg .prev{fill:var(--prev)}svg .axis{stroke:var(--line)}svg text{fill:var(--fg2);font:12px system-ui,sans-serif}
svg .lbl{text-anchor:middle}svg .name{fill:var(--fg);font-size:13px}.legend{color:var(--fg2);font-size:12px;margin:6px 0 0}
footer{color:var(--fg2);font-size:12px;margin-top:24px}
"#;

fn change_class(c: &str) -> &'static str {
    if c.starts_with('+') {
        "up"
    } else if c.starts_with('−') {
        "down"
    } else {
        ""
    }
}

/// The report as one self-contained HTML page (inline CSS, inline SVG, no scripts).
pub fn html(r: &WeekReport, s: &AppSettings, lang: &str) -> String {
    let title = tr(lang, "title", &[("week", &r.week)]);
    let mut o = String::new();
    let _ = write!(
        o,
        "<!DOCTYPE html>\n<html lang=\"{lang}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>{CSS}</style></head><body><main>",
        esc(&title)
    );
    let _ = write!(
        o,
        "<h1>{}</h1><p class=\"sub\">{}</p>",
        esc(&title),
        esc(&tr(
            lang,
            "period",
            &[("from", &iso(r.from_day)), ("to", &iso(r.to_day))]
        ))
    );
    if r.tokens == 0 && r.cost == 0.0 {
        let _ = write!(
            o,
            "<div class=\"card\"><p>{}</p></div>",
            esc(&tr(lang, "no_data", &[]))
        );
    }
    let _ = write!(
        o,
        "<div class=\"card\"><table><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr>",
        esc(&tr(lang, "metric", &[])),
        esc(&tr(lang, "this_week", &[])),
        esc(&tr(lang, "prev_week", &[])),
        esc(&tr(lang, "change", &[]))
    );
    for row in metric_rows(r, s, lang) {
        let _ = write!(
            o,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td class=\"{}\">{}</td></tr>",
            esc(&row.label),
            esc(&row.cur),
            esc(&row.prev),
            change_class(&row.change),
            esc(&row.change)
        );
    }
    o.push_str("</table></div>");
    let _ = write!(
        o,
        "<div class=\"card\"><h2>{}</h2>{}<p class=\"legend\">{}</p></div>",
        esc(&tr(lang, "daily_chart", &[])),
        daily_svg(r, lang),
        esc(&tr(lang, "legend", &[]))
    );
    for (title, col, kind, items) in [
        ("top_tools", "col_tool", "tool", &r.tools),
        ("top_models", "col_model", "model", &r.models),
    ] {
        if items.is_empty() {
            continue;
        }
        let _ = write!(
            o,
            "<div class=\"card\"><h2>{}</h2>{}<table><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr>",
            esc(&tr(lang, title, &[])),
            bars_svg(items, kind, lang),
            esc(&tr(lang, col, &[])),
            esc(&tr(lang, "tokens", &[])),
            esc(&tr(lang, "cost", &[])),
            esc(&tr(lang, "change", &[]))
        );
        for it in items.iter() {
            let c = change(lang, it.tokens as f64, it.prev_tokens as f64);
            let _ = write!(
                o,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td class=\"{}\">{}</td></tr>",
                esc(&item_label(kind, &it.id)),
                esc(&tokens(lang, it.tokens)),
                esc(&money(s, lang, it.cost)),
                change_class(&c),
                esc(&c)
            );
        }
        o.push_str("</table></div>");
    }
    let hl = highlights(r, s, lang);
    if !hl.is_empty() {
        let _ = write!(
            o,
            "<div class=\"card\"><h2>{}</h2><ul>",
            esc(&tr(lang, "highlights", &[]))
        );
        for h in hl {
            let _ = write!(o, "<li>{}</li>", esc(&h));
        }
        o.push_str("</ul></div>");
    }
    let _ = writeln!(
        o,
        "<footer>{} {}</footer></main></body></html>",
        esc(&mode_note(r, lang)),
        esc(&tr(lang, "footer", &[]))
    );
    o
}
