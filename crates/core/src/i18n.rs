//! Texts made outside the UI (tray, notifications, reports) in the four UI languages.

pub const LANGS: [&str; 4] = ["ru", "en", "de", "es"];

/// UI language from the OS locale, falling back to English.
pub fn system_language() -> &'static str {
    let loc = sys_locale::get_locale()
        .unwrap_or_default()
        .to_ascii_lowercase();
    LANGS
        .iter()
        .find(|l| loc.starts_with(*l))
        .copied()
        .unwrap_or("en")
}

fn idx(lang: &str) -> usize {
    match lang {
        "ru" => 0,
        "de" => 2,
        "es" => 3,
        _ => 1,
    }
}

/// `[ru, en, de, es]` for every key.
fn table(key: &str) -> Option<[&'static str; 4]> {
    Some(match key {
        "today" => [
            "Сегодня: {tokens} токенов · {cost}",
            "Today: {tokens} tokens · {cost}",
            "Heute: {tokens} Tokens · {cost}",
            "Hoy: {tokens} tokens · {cost}",
        ],
        "estimate" => ["оценка", "estimate", "Schätzung", "estimación"],
        "pace_hit" => [
            "в этом темпе 100% в {time}",
            "at this pace 100% at {time}",
            "bei diesem Tempo 100 % um {time}",
            "a este ritmo, 100 % a las {time}",
        ],
        "pace_safe" => [
            "до сброса 100% не наберётся",
            "will not hit 100% before reset",
            "erreicht vor dem Zurücksetzen keine 100 %",
            "no llegará al 100 % antes del reinicio",
        ],
        "resets_in" => [
            "сброс через {dur}",
            "resets in {dur}",
            "zurückgesetzt in {dur}",
            "se reinicia en {dur}",
        ],
        "weekly" => ["неделя", "weekly", "Woche", "semanal"],
        "open" => ["Открыть MyAIStats", "Open MyAIStats", "MyAIStats öffnen", "Abrir MyAIStats"],
        "rescan" => ["Пересканировать", "Rescan", "Neu einlesen", "Volver a escanear"],
        "quit" => ["Выйти", "Quit", "Beenden", "Salir"],
        "incognito" => ["Инкогнито", "Incognito", "Inkognito", "Incógnito"],
        "no_usage" => [
            "Сегодня ИИ-инструменты не использовались",
            "No AI usage today",
            "Heute keine KI-Nutzung",
            "Hoy no has usado IA",
        ],
        "limit_title" => [
            "{tool} {window}: {pct}%",
            "{tool} {window}: {pct}%",
            "{tool} {window}: {pct} %",
            "{tool} {window}: {pct} %",
        ],
        "limit_body" => [
            "Использовано {pct}% окна. {reset}",
            "{pct}% of the window used. {reset}",
            "{pct} % des Fensters verbraucht. {reset}",
            "Has usado el {pct} % de la ventana. {reset}",
        ],
        "limit_body_est" => [
            "Около {pct}% окна по оценке. {reset}",
            "About {pct}% of the window used (estimate). {reset}",
            "Etwa {pct} % des Fensters verbraucht (Schätzung). {reset}",
            "Has usado cerca del {pct} % de la ventana (estimación). {reset}",
        ],
        "limit_full_title" => [
            "{tool} {window}: лимит исчерпан",
            "{tool} {window}: limit reached",
            "{tool} {window}: Limit erreicht",
            "{tool} {window}: límite alcanzado",
        ],
        "reset_at" => ["Сброс в {time}.", "Resets at {time}.", "Zurückgesetzt um {time}.", "Se reinicia a las {time}."],
        "reset_title" => [
            "{tool} {window}: окно сброшено",
            "{tool} {window} has reset",
            "{tool} {window} wurde zurückgesetzt",
            "{tool} {window} se ha reiniciado",
        ],
        "reset_body" => [
            "Можно работать дальше: окно снова на нуле.",
            "You can carry on: the window is back at zero.",
            "Es kann weitergehen: Das Fenster steht wieder bei null.",
            "Puedes seguir: la ventana vuelve a estar a cero.",
        ],
        "budget_title" => ["Бюджет превышен", "Budget exceeded", "Budget überschritten", "Presupuesto superado"],
        "budget_body" => [
            "{period}{tool}: {used} из {amount}.",
            "{period}{tool}: {used} of {amount}.",
            "{period}{tool}: {used} von {amount}.",
            "{period}{tool}: {used} de {amount}.",
        ],
        "period_daily" => ["Дневной бюджет", "Daily budget", "Tagesbudget", "Presupuesto diario"],
        "period_weekly" => ["Недельный бюджет", "Weekly budget", "Wochenbudget", "Presupuesto semanal"],
        "period_monthly" => ["Месячный бюджет", "Monthly budget", "Monatsbudget", "Presupuesto mensual"],
        "anomaly_title" => [
            "Необычные траты сегодня",
            "Unusual spend today",
            "Ungewöhnlich hohe Ausgaben heute",
            "Gasto inusual hoy",
        ],
        "anomaly_title_tool" => [
            "{tool}: необычные траты сегодня",
            "{tool}: unusual spend today",
            "{tool}: ungewöhnlich hohe Ausgaben heute",
            "{tool}: gasto inusual hoy",
        ],
        "anomaly_body" => [
            "Сегодня вы потратили в {ratio} раза больше обычного ({spend}).",
            "Today you spent {ratio}× more than usual ({spend}).",
            "Heute haben Sie {ratio}-mal so viel ausgegeben wie üblich ({spend}).",
            "Hoy has gastado {ratio} veces más de lo habitual ({spend}).",
        ],
        "cause_session" => [
            "{share}% — одна сессия {tool} в {project}, {start}–{end}.",
            "{share}% of it is one {tool} session in {project}, {start}–{end}.",
            "{share} % davon entfallen auf eine {tool}-Sitzung in {project}, {start}–{end}.",
            "El {share} % es una sola sesión de {tool} en {project}, {start}–{end}.",
        ],
        "cause_project" => [
            "{share}% пришлось на проект {project}.",
            "{share}% of it is in {project}.",
            "{share} % davon entfallen auf {project}.",
            "El {share} % corresponde a {project}.",
        ],
        "cause_model" => [
            "{share}% пришлось на {model}.",
            "{share}% of it is {model}.",
            "{share} % davon entfallen auf {model}.",
            "El {share} % corresponde a {model}.",
        ],
        "context_title" => [
            "Контекст разросся",
            "Context is getting large",
            "Der Kontext wird groß",
            "El contexto está creciendo mucho",
        ],
        "context_body" => [
            "Сессия {tool} в {project}: {pct}% окна контекста. {advice}",
            "{tool} session in {project}: {pct}% of the context window. {advice}",
            "{tool}-Sitzung in {project}: {pct} % des Kontextfensters. {advice}",
            "Sesión de {tool} en {project}: {pct} % de la ventana de contexto. {advice}",
        ],
        "context_growth_body" => [
            "Сессия {tool} в {project}: запрос стоит в {g} раза дороже, чем в начале. {advice}",
            "{tool} session in {project}: each request costs {g}× more than at the start. {advice}",
            "{tool}-Sitzung in {project}: Jede Anfrage kostet {g}-mal so viel wie am Anfang. {advice}",
            "Sesión de {tool} en {project}: cada solicitud cuesta {g} veces más que al principio. {advice}",
        ],
        "advice_compact" => [
            "Выполните /compact.",
            "Run /compact.",
            "Führen Sie /compact aus.",
            "Ejecuta /compact.",
        ],
        "advice_new_session" => [
            "Начните новую сессию.",
            "Start a new session.",
            "Starten Sie eine neue Sitzung.",
            "Empieza una sesión nueva.",
        ],
        "unknown_project" => ["без проекта", "no project", "ohne Projekt", "sin proyecto"],
        "achievement_title" => [
            "Новое достижение",
            "Achievement unlocked",
            "Erfolg freigeschaltet",
            "Logro desbloqueado",
        ],
        _ => return None,
    })
}

/// Achievement names `[ru, en, de, es]`; the UI has the same names in its locale files.
const ACHIEVEMENTS: [(&str, [&str; 4]); 24] = [
    (
        "first_session",
        [
            "Первая сессия",
            "First session",
            "Erste Sitzung",
            "Primera sesión",
        ],
    ),
    (
        "sessions_100",
        [
            "100 сессий",
            "100 sessions",
            "100 Sitzungen",
            "100 sesiones",
        ],
    ),
    (
        "sessions_1000",
        [
            "1000 сессий",
            "1,000 sessions",
            "1.000 Sitzungen",
            "1000 sesiones",
        ],
    ),
    (
        "tokens_1m",
        [
            "Миллион токенов",
            "A million tokens",
            "Eine Million Tokens",
            "Un millón de tokens",
        ],
    ),
    (
        "tokens_10m",
        [
            "10 млн токенов",
            "10M tokens",
            "10 Mio. Tokens",
            "10 M de tokens",
        ],
    ),
    (
        "tokens_100m",
        [
            "100 млн токенов",
            "100M tokens",
            "100 Mio. Tokens",
            "100 M de tokens",
        ],
    ),
    (
        "tokens_1b",
        [
            "Миллиард токенов",
            "A billion tokens",
            "Eine Milliarde Tokens",
            "Mil millones de tokens",
        ],
    ),
    (
        "cost_100",
        [
            "$100 по ценам API",
            "$100 at API prices",
            "100 $ zu API-Preisen",
            "100 $ a precios de API",
        ],
    ),
    (
        "cost_1k",
        [
            "$1000 по ценам API",
            "$1,000 at API prices",
            "1.000 $ zu API-Preisen",
            "1000 $ a precios de API",
        ],
    ),
    (
        "cost_10k",
        [
            "$10 000 по ценам API",
            "$10,000 at API prices",
            "10.000 $ zu API-Preisen",
            "10 000 $ a precios de API",
        ],
    ),
    (
        "big_day",
        ["Большой день", "Big day", "Großer Tag", "Gran día"],
    ),
    (
        "subscription_crusher",
        [
            "Подписка окупилась ×10",
            "Subscription crusher",
            "Abo-Bezwinger",
            "Suscripción exprimida",
        ],
    ),
    (
        "streak_7",
        [
            "Неделя подряд",
            "7-day streak",
            "7 Tage am Stück",
            "Racha de 7 días",
        ],
    ),
    (
        "streak_30",
        [
            "Месяц подряд",
            "30-day streak",
            "30 Tage am Stück",
            "Racha de 30 días",
        ],
    ),
    (
        "streak_100",
        [
            "100 дней подряд",
            "100-day streak",
            "100 Tage am Stück",
            "Racha de 100 días",
        ],
    ),
    (
        "night_coder",
        [
            "Ночной кодер",
            "Night coder",
            "Nachtprogrammierer",
            "Programador nocturno",
        ],
    ),
    (
        "early_bird",
        ["Ранняя пташка", "Early bird", "Frühaufsteher", "Madrugador"],
    ),
    (
        "weekend_warrior",
        [
            "Воин выходных",
            "Weekend warrior",
            "Wochenendkrieger",
            "Guerrero de fin de semana",
        ],
    ),
    (
        "comeback",
        ["Возвращение", "Comeback", "Comeback", "Regreso"],
    ),
    (
        "polyglot",
        ["Полиглот", "Polyglot", "Polyglott", "Políglota"],
    ),
    (
        "model_collector",
        [
            "Коллекционер моделей",
            "Model collector",
            "Modellsammler",
            "Coleccionista de modelos",
        ],
    ),
    (
        "explorer",
        ["Исследователь", "Explorer", "Entdecker", "Explorador"],
    ),
    ("marathon", ["Марафон", "Marathon", "Marathon", "Maratón"]),
    (
        "cache_master",
        [
            "Мастер кэша",
            "Cache master",
            "Cache-Meister",
            "Maestro de la caché",
        ],
    ),
];

pub fn achievement_name(lang: &str, id: &str) -> String {
    ACHIEVEMENTS
        .iter()
        .find(|a| a.0 == id)
        .map_or(id, |a| a.1[idx(lang)])
        .to_string()
}

/// Translate `key` and fill `{name}` placeholders.
pub fn t(lang: &str, key: &str, args: &[(&str, &str)]) -> String {
    let mut s = table(key).map_or(key, |row| row[idx(lang)]).to_string();
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

fn decimal(lang: &str, x: f64, digits: usize) -> String {
    let s = format!("{x:.digits$}");
    let s = if digits > 0 {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    };
    if lang == "en" {
        s
    } else {
        s.replace('.', ",")
    }
}

/// `12.3M`, `12,3 млн`, `12,3 Mio.`, `12,3 M`.
pub fn compact(lang: &str, n: f64) -> String {
    let units: [&str; 3] = match lang {
        "ru" => [" тыс.", " млн", " млрд"],
        "de" => [" Tsd.", " Mio.", " Mrd."],
        "es" => [" mil", " M", " mil M"],
        _ => ["K", "M", "B"],
    };
    let a = n.abs();
    let (v, u) = if a >= 1e9 {
        (n / 1e9, units[2])
    } else if a >= 1e6 {
        (n / 1e6, units[1])
    } else if a >= 1e3 {
        (n / 1e3, units[0])
    } else {
        return decimal(lang, n, 0);
    };
    format!("{}{u}", decimal(lang, v, 1))
}

/// Money in the display currency (`rate` units per USD).
pub fn money(lang: &str, currency: &str, rate: f64, usd: f64) -> String {
    let v = usd
        * if rate.is_finite() && rate > 0.0 {
            rate
        } else {
            1.0
        };
    let num = {
        let s = format!("{v:.2}");
        if lang == "en" {
            s
        } else {
            s.replace('.', ",")
        }
    };
    match (currency, lang) {
        ("USD", "en") => format!("${num}"),
        ("USD", _) => format!("{num} $"),
        ("EUR", "en") => format!("€{num}"),
        ("EUR", _) => format!("{num} €"),
        ("GBP", _) => format!("£{num}"),
        ("RUB", _) => format!("{num} ₽"),
        (c, _) => format!("{num} {c}"),
    }
}

/// `1h 40m` style durations.
pub fn duration(lang: &str, ms: i64) -> String {
    let m = (ms.max(0) + 59_999) / 60_000;
    let (h, m) = (m / 60, m % 60);
    let (hu, mu) = match lang {
        "ru" => (" ч", " мин"),
        "de" => (" Std.", " Min."),
        "es" => (" h", " min"),
        _ => ("h", "m"),
    };
    match (h, m) {
        (0, m) => format!("{m}{mu}"),
        (h, 0) => format!("{h}{hu}"),
        (h, m) => format!("{h}{hu} {m}{mu}"),
    }
}

/// Short display name of a tool id.
pub fn tool_name(id: &str) -> String {
    match id {
        "claude_code" => "Claude".into(),
        "codex" => "Codex".into(),
        "antigravity" => "Antigravity".into(),
        "gemini" => "Gemini".into(),
        "copilot" => "Copilot".into(),
        "cursor" => "Cursor".into(),
        "opencode" => "OpenCode".into(),
        "cline" => "Cline".into(),
        other => {
            let mut c = other.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        }
    }
}

/// Short label of a limit window.
pub fn window_name(lang: &str, w: &str) -> String {
    match w {
        "5h" => "5h".into(),
        "weekly" => t(lang, "weekly", &[]),
        _ => match w.strip_prefix("model_weekly:") {
            Some(m) => format!("{} {m}", t(lang, "weekly", &[])),
            None => w.into(),
        },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_achievement_has_a_name_in_every_language() {
        for (id, _, _) in crate::achievements::DEFS {
            for lang in LANGS {
                assert_ne!(super::achievement_name(lang, id), id, "{lang}: {id}");
            }
        }
    }

    use super::*;

    #[test]
    fn every_key_has_four_non_empty_texts() {
        for key in [
            "today",
            "estimate",
            "pace_hit",
            "pace_safe",
            "resets_in",
            "weekly",
            "open",
            "rescan",
            "quit",
            "incognito",
            "no_usage",
            "limit_title",
            "limit_body",
            "limit_body_est",
            "limit_full_title",
            "reset_at",
            "reset_title",
            "reset_body",
            "budget_title",
            "budget_body",
            "period_daily",
            "period_weekly",
            "period_monthly",
            "anomaly_title",
            "anomaly_title_tool",
            "anomaly_body",
            "cause_session",
            "cause_project",
            "cause_model",
            "context_title",
            "context_body",
            "context_growth_body",
            "advice_compact",
            "advice_new_session",
            "unknown_project",
        ] {
            let row = table(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!(row.iter().all(|s| !s.trim().is_empty()), "{key}");
            let holes = |s: &str| s.matches('{').count();
            assert!(
                row.iter().all(|s| holes(s) == holes(row[1])),
                "{key}: placeholders differ"
            );
        }
    }

    #[test]
    fn formats() {
        assert_eq!(compact("en", 12_340_000.0), "12.3M");
        assert_eq!(compact("ru", 1_200_000.0), "1,2 млн");
        assert_eq!(compact("de", 1_200_000.0), "1,2 Mio.");
        assert_eq!(compact("es", 1_200_000.0), "1,2 M");
        assert_eq!(compact("en", 999.0), "999");
        assert_eq!(money("en", "USD", 1.0, 4.5), "$4.50");
        assert_eq!(money("de", "EUR", 0.5, 10.0), "5,00 €");
        assert_eq!(duration("en", 100 * 60_000), "1h 40m");
        assert_eq!(duration("ru", 30 * 60_000), "30 мин");
        assert_eq!(t("ru", "resets_in", &[("dur", "1 ч")]), "сброс через 1 ч");
        assert_eq!(window_name("de", "weekly"), "Woche");
    }
}
