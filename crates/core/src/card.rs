//! README card: a small, GitHub-safe SVG with the main numbers and a year heatmap.
//!
//! The SVG has no scripts, no external fonts or images, no `foreignObject` and no links. Fixed
//! themes use presentation attributes only; the `auto` theme adds one `<style>` element with a
//! `prefers-color-scheme` media query, which is the only way to follow the reader's theme.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use chrono::Datelike;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::i18n;
use crate::query::{bucket_start, streaks, Granularity};
use crate::settings::AppSettings;
use crate::tz::date_from_day;

/// Weeks in the heatmap (a full year plus the current, partial week).
pub const WEEKS: i64 = 53;
/// Hard size limit for the generated file.
pub const MAX_BYTES: usize = 50 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum CardTheme {
    Light,
    Dark,
    #[default]
    Auto,
}

/// Numbers shown on the card.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CardData {
    pub total_tokens: i64,
    /// All-time cost at API prices, USD.
    pub cost_api: f64,
    pub top_tool: Option<String>,
    pub top_model: Option<String>,
    pub current_streak: i64,
    pub longest_streak: i64,
    /// First day of the heatmap (start of a week).
    pub from_day: i64,
    pub today: i64,
    pub week_starts_monday: bool,
    /// Tokens per day from `from_day` to `today`.
    pub days: Vec<i64>,
}

/// Collect the card's numbers. Totals, tops and streaks are all-time; the heatmap covers the
/// last [`WEEKS`] weeks up to `today`.
pub fn data(conn: &Connection, s: &AppSettings, today: i64) -> Result<CardData> {
    const TOK: &str = "input + output + reasoning + cache_read + cache_write_5m + cache_write_1h";
    let (total_tokens, cost_api): (i64, f64) = conn.query_row(
        &format!("SELECT COALESCE(SUM({TOK}), 0), COALESCE(SUM(cost_api), 0) FROM daily_rollup"),
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let top = |col: &str| -> Result<Option<String>> {
        let q = format!(
            "SELECT {col} FROM daily_rollup WHERE {col} <> '' GROUP BY {col}
             ORDER BY SUM({TOK}) DESC, {col} LIMIT 1"
        );
        let mut st = conn.prepare(&q)?;
        let mut rows = st.query([])?;
        Ok(match rows.next()? {
            Some(r) => Some(r.get(0)?),
            None => None,
        })
    };
    let top_tool = top("source")?;
    let top_model = top("model")?;

    let mut active = BTreeSet::new();
    {
        let mut st = conn.prepare(&format!(
            "SELECT day FROM daily_rollup GROUP BY day HAVING SUM({TOK}) > 0"
        ))?;
        for d in st.query_map([], |r| r.get::<_, i64>(0))? {
            active.insert(d?);
        }
    }
    let st = streaks(&active, today);

    let from_day = bucket_start(today, Granularity::Week, s.week_starts_monday) - (WEEKS - 1) * 7;
    let mut per_day: HashMap<i64, i64> = HashMap::new();
    {
        let mut q = conn.prepare(&format!(
            "SELECT day, SUM({TOK}) FROM daily_rollup WHERE day BETWEEN ?1 AND ?2 GROUP BY day"
        ))?;
        for r in q.query_map(params![from_day, today], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })? {
            let (d, t) = r?;
            per_day.insert(d, t);
        }
    }
    let days = (from_day..=today)
        .map(|d| per_day.get(&d).copied().unwrap_or(0))
        .collect();
    Ok(CardData {
        total_tokens,
        cost_api,
        top_tool,
        top_model,
        current_streak: st.current,
        longest_streak: st.longest,
        from_day,
        today,
        week_starts_monday: s.week_starts_monday,
        days,
    })
}

/// Render options.
#[derive(Debug, Clone)]
pub struct CardOptions<'a> {
    pub theme: CardTheme,
    pub show_cost: bool,
    pub lang: &'a str,
    pub currency: &'a str,
    pub currency_rate: f64,
}

impl<'a> CardOptions<'a> {
    pub fn from_settings(s: &'a AppSettings, lang: &'a str) -> Self {
        CardOptions {
            theme: s.card_theme,
            show_cost: s.card_show_cost,
            lang,
            currency: &s.currency,
            currency_rate: s.currency_rate,
        }
    }
}

/// Colour roles; `[light, dark]`.
#[derive(Clone, Copy)]
enum Role {
    Bg,
    Border,
    Fg,
    Muted,
    Accent,
    L0,
    L1,
    L2,
    L3,
    L4,
}

const ROLES: [(Role, &str, [&str; 2]); 10] = [
    (Role::Bg, "bg", ["#ffffff", "#16161e"]),
    (Role::Border, "bd", ["#e4e4ee", "#2a2a36"]),
    (Role::Fg, "fg", ["#17171f", "#ececf3"]),
    (Role::Muted, "mu", ["#5b5b6b", "#9a9aac"]),
    (Role::Accent, "ac", ["#6d56f5", "#b9a8ff"]),
    (Role::L0, "l0", ["#ebebf2", "#23232e"]),
    (Role::L1, "l1", ["#d9d1ff", "#3b3270"]),
    (Role::L2, "l2", ["#b3a3ff", "#5a49b8"]),
    (Role::L3, "l3", ["#8b73fb", "#8b73fb"]),
    (Role::L4, "l4", ["#6d56f5", "#c9bcff"]),
];

fn role(r: Role) -> &'static (Role, &'static str, [&'static str; 2]) {
    &ROLES[r as usize]
}

/// A paint attribute: a fill colour for fixed themes, a class for `auto`.
fn paint(theme: CardTheme, r: Role, attr: &str) -> String {
    let (_, class, colours) = role(r);
    match theme {
        CardTheme::Light => format!(" {attr}=\"{}\"", colours[0]),
        CardTheme::Dark => format!(" {attr}=\"{}\"", colours[1]),
        CardTheme::Auto if attr == "fill" => format!(" class=\"{class}\""),
        CardTheme::Auto => format!(" class=\"{class}s\""),
    }
}

fn auto_style() -> String {
    let mut light = String::new();
    let mut dark = String::new();
    for (_, c, v) in ROLES.iter() {
        let _ = write!(light, ".{c}{{fill:{}}}.{c}s{{stroke:{}}}", v[0], v[0]);
        let _ = write!(dark, ".{c}{{fill:{}}}.{c}s{{stroke:{}}}", v[1], v[1]);
    }
    format!("<style>{light}@media (prefers-color-scheme:dark){{{dark}}}</style>")
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Shorten to `max` characters with an ellipsis.
fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let t: String = s.chars().take(max - 1).collect();
        format!("{t}…")
    }
}

fn text(lang: &str, key: &str) -> &'static str {
    let i = match lang {
        "ru" => 0,
        "de" => 2,
        "es" => 3,
        _ => 1,
    };
    let row: [&str; 4] = match key {
        "subtitle" => [
            "Использование ИИ в коде",
            "AI coding usage",
            "KI-Nutzung beim Coden",
            "Uso de IA al programar",
        ],
        "tokens" => [
            "Токенов всего",
            "Total tokens",
            "Tokens gesamt",
            "Tokens en total",
        ],
        "cost" => [
            "По ценам API",
            "At API prices",
            "Zu API-Preisen",
            "A precios de API",
        ],
        "current" => [
            "Серия сейчас",
            "Current streak",
            "Aktuelle Serie",
            "Racha actual",
        ],
        "longest" => [
            "Лучшая серия",
            "Longest streak",
            "Längste Serie",
            "Racha más larga",
        ],
        "tool" => [
            "Главный инструмент",
            "Top tool",
            "Top-Tool",
            "Herramienta principal",
        ],
        "model" => [
            "Главная модель",
            "Top model",
            "Top-Modell",
            "Modelo principal",
        ],
        "year" => [
            "Последние 12 месяцев",
            "Last 12 months",
            "Letzte 12 Monate",
            "Últimos 12 meses",
        ],
        "less" => ["Меньше", "Less", "Weniger", "Menos"],
        "more" => ["Больше", "More", "Mehr", "Más"],
        "none" => ["—", "—", "—", "—"],
        "title" => [
            "Статистика MyAIStats",
            "MyAIStats card",
            "MyAIStats-Karte",
            "Tarjeta de MyAIStats",
        ],
        _ => ["", "", "", ""],
    };
    row[i]
}

fn days_word(lang: &str, n: i64) -> &'static str {
    let (n10, n100) = (n % 10, n % 100);
    match lang {
        "ru" => {
            if n10 == 1 && n100 != 11 {
                "день"
            } else if (2..=4).contains(&n10) && !(12..=14).contains(&n100) {
                "дня"
            } else {
                "дней"
            }
        }
        "de" => {
            if n == 1 {
                "Tag"
            } else {
                "Tage"
            }
        }
        "es" => {
            if n == 1 {
                "día"
            } else {
                "días"
            }
        }
        _ => {
            if n == 1 {
                "day"
            } else {
                "days"
            }
        }
    }
}

fn month_short(lang: &str, m: u32) -> &'static str {
    const RU: [&str; 12] = [
        "янв", "фев", "мар", "апр", "май", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ];
    const EN: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const DE: [&str; 12] = [
        "Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
    ];
    const ES: [&str; 12] = [
        "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
    ];
    let t = match lang {
        "ru" => &RU,
        "de" => &DE,
        "es" => &ES,
        _ => &EN,
    };
    t[(m.clamp(1, 12) - 1) as usize]
}

/// Money without cents and with thousands separators: `$4,321`, `4 321 $`, `4.321 €`.
fn whole_money(lang: &str, currency: &str, rate: f64, usd: f64) -> String {
    let rate = if rate.is_finite() && rate > 0.0 {
        rate
    } else {
        1.0
    };
    let n = (usd * rate).round().max(0.0) as i64;
    let sep = match lang {
        "en" => ",",
        "ru" => "\u{a0}",
        _ => ".",
    };
    let digits = n.to_string();
    let mut grouped = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push_str(sep);
        }
        grouped.push(ch);
    }
    let zero = i18n::money(lang, currency, 1.0, 0.0);
    zero.replacen("0.00", &grouped, 1)
        .replacen("0,00", &grouped, 1)
}

/// Heat level 0–4 by quartiles of the active days.
fn levels(days: &[i64]) -> Vec<u8> {
    let mut active: Vec<i64> = days.iter().copied().filter(|&t| t > 0).collect();
    active.sort_unstable();
    let q = |p: f64| -> i64 {
        if active.is_empty() {
            return 0;
        }
        active[((active.len() - 1) as f64 * p).round() as usize]
    };
    let (q1, q2, q3) = (q(0.25), q(0.5), q(0.75));
    days.iter()
        .map(|&t| match t {
            t if t <= 0 => 0,
            t if t <= q1 => 1,
            t if t <= q2 => 2,
            t if t <= q3 => 3,
            _ => 4,
        })
        .collect()
}

pub const WIDTH: i64 = 560;
pub const HEIGHT: i64 = 252;
const PAD: i64 = 16;
const CELL: i64 = 8;
const STEP: i64 = 10;

/// The card as an SVG document.
pub fn render(d: &CardData, o: &CardOptions) -> String {
    let th = o.theme;
    let lang = o.lang;
    let mut s = String::with_capacity(24 * 1024);
    let font = "-apple-system,BlinkMacSystemFont,'Segoe UI',Helvetica,Arial,sans-serif";
    let _ = write!(
        s,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{WIDTH}\" height=\"{HEIGHT}\" viewBox=\"0 0 {WIDTH} {HEIGHT}\" role=\"img\" aria-labelledby=\"t\" font-family=\"{font}\">"
    );
    let summary = format!(
        "{}: {} {}",
        text(lang, "title"),
        i18n::compact(lang, d.total_tokens as f64),
        text(lang, "tokens").to_lowercase()
    );
    let _ = write!(s, "<title id=\"t\">{}</title>", esc(&summary));
    if th == CardTheme::Auto {
        s.push_str(&auto_style());
    }
    let frame = match th {
        CardTheme::Auto => " class=\"bg bds\"".to_string(),
        _ => format!(
            "{}{}",
            paint(th, Role::Bg, "fill"),
            paint(th, Role::Border, "stroke")
        ),
    };
    let _ = write!(
        s,
        "<rect x=\"0.5\" y=\"0.5\" width=\"{}\" height=\"{}\" rx=\"10\"{frame} stroke-width=\"1\"/>",
        WIDTH - 1,
        HEIGHT - 1,
    );

    // Header.
    let _ = write!(
        s,
        "<text x=\"{PAD}\" y=\"30\" font-size=\"16\" font-weight=\"700\"{}>MyAIStats</text>",
        paint(th, Role::Fg, "fill")
    );
    let _ = write!(
        s,
        "<text x=\"{}\" y=\"30\" font-size=\"12\" text-anchor=\"end\"{}>{}</text>",
        WIDTH - PAD,
        paint(th, Role::Muted, "fill"),
        esc(text(lang, "subtitle"))
    );

    // Big numbers.
    let mut cells: Vec<(&str, String, Option<String>)> = vec![(
        text(lang, "tokens"),
        i18n::compact(lang, d.total_tokens as f64),
        None,
    )];
    if o.show_cost {
        cells.push((
            text(lang, "cost"),
            whole_money(lang, o.currency, o.currency_rate, d.cost_api),
            None,
        ));
    }
    cells.push((
        text(lang, "current"),
        d.current_streak.to_string(),
        Some(days_word(lang, d.current_streak).to_string()),
    ));
    cells.push((
        text(lang, "longest"),
        d.longest_streak.to_string(),
        Some(days_word(lang, d.longest_streak).to_string()),
    ));
    let col = (WIDTH - 2 * PAD) / cells.len() as i64;
    for (i, (label, value, unit)) in cells.iter().enumerate() {
        let x = PAD + i as i64 * col;
        let _ = write!(
            s,
            "<text x=\"{x}\" y=\"66\" font-size=\"22\" font-weight=\"700\"{}>{}",
            paint(th, if i == 0 { Role::Accent } else { Role::Fg }, "fill"),
            esc(value)
        );
        if let Some(u) = unit {
            let _ = write!(
                s,
                "<tspan font-size=\"12\" font-weight=\"400\" dx=\"4\"{}>{}</tspan>",
                paint(th, Role::Muted, "fill"),
                esc(u)
            );
        }
        s.push_str("</text>");
        let _ = write!(
            s,
            "<text x=\"{x}\" y=\"84\" font-size=\"11\"{}>{}</text>",
            paint(th, Role::Muted, "fill"),
            esc(label)
        );
    }

    // Top tool and model.
    let none = text(lang, "none").to_string();
    let tool = d
        .top_tool
        .as_deref()
        .map(i18n::tool_name)
        .unwrap_or_else(|| none.clone());
    let model = d.top_model.clone().unwrap_or(none);
    for (i, (label, value)) in [
        (text(lang, "tool"), tool),
        (text(lang, "model"), clip(&model, 30)),
    ]
    .iter()
    .enumerate()
    {
        let x = PAD + i as i64 * (WIDTH - 2 * PAD) / 2;
        let _ = write!(
            s,
            "<text x=\"{x}\" y=\"112\" font-size=\"11\"{}>{}</text><text x=\"{x}\" y=\"129\" font-size=\"13\" font-weight=\"600\"{}>{}</text>",
            paint(th, Role::Muted, "fill"),
            esc(label),
            paint(th, Role::Fg, "fill"),
            esc(value)
        );
    }

    // Heatmap: one column per week, one row per weekday.
    let top = 164;
    let _ = write!(
        s,
        "<text x=\"{PAD}\" y=\"151\" font-size=\"11\"{}>{}</text>",
        paint(th, Role::Muted, "fill"),
        esc(text(lang, "year"))
    );
    let lv = levels(&d.days);
    let mut last_month = 0;
    let mut month_labels = String::new();
    let mut rects = String::new();
    for (i, level) in lv.iter().enumerate() {
        let day = d.from_day + i as i64;
        let (w, r) = (i as i64 / 7, i as i64 % 7);
        let x = PAD + w * STEP;
        let y = top + r * STEP;
        if r == 0 {
            let date = date_from_day(day);
            // Label the first full week of each month, leaving room after the previous label.
            if date.month() != last_month && date.day() <= 7 && w < WEEKS - 2 {
                if last_month != 0 || w > 0 {
                    let _ = write!(
                        month_labels,
                        "<text x=\"{x}\" y=\"{}\" font-size=\"9\"{}>{}</text>",
                        top + 7 * STEP + 10,
                        paint(th, Role::Muted, "fill"),
                        month_short(lang, date.month())
                    );
                }
                last_month = date.month();
            } else if last_month == 0 {
                last_month = date.month();
            }
        }
        let fill = [Role::L0, Role::L1, Role::L2, Role::L3, Role::L4][*level as usize];
        let _ = write!(
            rects,
            "<rect x=\"{x}\" y=\"{y}\" width=\"{CELL}\" height=\"{CELL}\" rx=\"2\"{}/>",
            paint(th, fill, "fill")
        );
    }
    s.push_str(&rects);
    s.push_str(&month_labels);

    // Legend, on the heatmap's title line.
    let ly = 151;
    // Text width estimate at 9 px: about 5 px per character.
    let more = text(lang, "more");
    let lx = WIDTH - PAD - more.chars().count() as i64 * 5 - 4 - 5 * STEP;
    let _ = write!(
        s,
        "<text x=\"{}\" y=\"{ly}\" font-size=\"9\" text-anchor=\"end\"{}>{}</text>",
        lx - 4,
        paint(th, Role::Muted, "fill"),
        esc(text(lang, "less"))
    );
    for (i, r) in [Role::L0, Role::L1, Role::L2, Role::L3, Role::L4]
        .iter()
        .enumerate()
    {
        let _ = write!(
            s,
            "<rect x=\"{}\" y=\"{}\" width=\"{CELL}\" height=\"{CELL}\" rx=\"2\"{}/>",
            lx + i as i64 * STEP,
            ly - CELL,
            paint(th, *r, "fill")
        );
    }
    let _ = write!(
        s,
        "<text x=\"{}\" y=\"{ly}\" font-size=\"9\" text-anchor=\"end\"{}>{}</text>",
        WIDTH - PAD,
        paint(th, Role::Muted, "fill"),
        esc(more)
    );
    s.push_str("</svg>\n");
    s
}

/// Write the card atomically to `path`.
pub fn save(svg: &str, path: &Path) -> Result<()> {
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    crate::statusline::write_atomic(path, svg.as_bytes())
}

/// Markdown to paste into a README: the file name relative to the repository root.
pub fn markdown_snippet(path: &str) -> String {
    let name = Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "myaistats.svg".into());
    format!("![MyAIStats]({name})")
}

#[cfg(test)]
mod tests;
