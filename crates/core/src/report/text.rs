//! Report texts in the four UI languages (`[ru, en, de, es]`).

const TEXTS: &[(&str, [&str; 4])] = &[
    (
        "title",
        [
            "Недельный отчёт MyAIStats {week}",
            "MyAIStats weekly report {week}",
            "MyAIStats-Wochenbericht {week}",
            "Informe semanal de MyAIStats {week}",
        ],
    ),
    (
        "period",
        [
            "{from} – {to}, в сравнении с предыдущей неделей",
            "{from} – {to}, compared with the week before",
            "{from} – {to}, verglichen mit der Vorwoche",
            "{from} – {to}, comparado con la semana anterior",
        ],
    ),
    ("metric", ["Показатель", "Metric", "Kennzahl", "Métrica"]),
    ("this_week", ["Эта неделя", "This week", "Diese Woche", "Esta semana"]),
    ("prev_week", ["Прошлая неделя", "Week before", "Vorwoche", "Semana anterior"]),
    ("change", ["Изменение", "Change", "Änderung", "Cambio"]),
    ("tokens", ["Токены", "Tokens", "Tokens", "Tokens"]),
    ("cost", ["Стоимость", "Cost", "Kosten", "Coste"]),
    ("sessions", ["Сессии", "Sessions", "Sitzungen", "Sesiones"]),
    ("active_time", ["Активное время", "Active time", "Aktive Zeit", "Tiempo activo"]),
    ("top_tools", ["Инструменты", "Top tools", "Top-Tools", "Herramientas principales"]),
    ("top_models", ["Модели", "Top models", "Top-Modelle", "Modelos principales"]),
    ("col_tool", ["Инструмент", "Tool", "Tool", "Herramienta"]),
    ("col_model", ["Модель", "Model", "Modell", "Modelo"]),
    ("highlights", ["Главное", "Highlights", "Höhepunkte", "Lo más destacado"]),
    ("daily_chart", ["Токены по дням", "Tokens per day", "Tokens pro Tag", "Tokens por día"]),
    (
        "legend",
        [
            "светлые столбцы — прошлая неделя",
            "light bars: the week before",
            "helle Balken: Vorwoche",
            "barras claras: semana anterior",
        ],
    ),
    (
        "biggest_session",
        [
            "Самая большая сессия: {tool}, {model}, {project} — {tokens} токенов, {cost}, {duration}",
            "Biggest session: {tool}, {model}, {project}: {tokens} tokens, {cost}, {duration}",
            "Größte Sitzung: {tool}, {model}, {project}: {tokens} Tokens, {cost}, {duration}",
            "Sesión más grande: {tool}, {model}, {project}: {tokens} tokens, {cost}, {duration}",
        ],
    ),
    (
        "feature",
        [
            "Самая дорогая задача: {name} — {cost}, коммитов: {commits}",
            "Most expensive feature: {name}: {cost}, commits: {commits}",
            "Teuerstes Feature: {name}: {cost}, Commits: {commits}",
            "Funcionalidad más cara: {name}: {cost}, commits: {commits}",
        ],
    ),
    (
        "savings",
        [
            "Возможная экономия: около {amount} в месяц (подробно — на экране «Экономия»)",
            "Possible savings: about {amount} a month (details on the Savings screen)",
            "Mögliche Einsparung: etwa {amount} pro Monat (Details unter „Einsparungen“)",
            "Ahorro posible: unos {amount} al mes (detalles en la pantalla Ahorro)",
        ],
    ),
    (
        "no_savings",
        [
            "Возможностей сэкономить на этой неделе не найдено",
            "No savings found this week",
            "Diese Woche wurden keine Einsparungen gefunden",
            "No se encontraron ahorros esta semana",
        ],
    ),
    (
        "forecast",
        [
            "Прогноз на месяц: около {expected} (от {low} до {high})",
            "Month forecast: about {expected} ({low} to {high})",
            "Monatsprognose: etwa {expected} ({low} bis {high})",
            "Previsión del mes: unos {expected} (de {low} a {high})",
        ],
    ),
    (
        "achievements",
        [
            "Новые достижения: {list}",
            "New achievements: {list}",
            "Neue Erfolge: {list}",
            "Nuevos logros: {list}",
        ],
    ),
    (
        "no_data",
        [
            "На этой неделе ИИ-инструменты не использовались.",
            "No AI usage this week.",
            "Diese Woche gab es keine KI-Nutzung.",
            "Esta semana no hubo uso de IA.",
        ],
    ),
    ("new", ["новое", "new", "neu", "nuevo"]),
    ("no_project", ["без проекта", "no project", "kein Projekt", "sin proyecto"]),
    (
        "mode_api",
        [
            "Стоимость — по ценам API.",
            "Costs are at API prices.",
            "Kosten zu API-Preisen.",
            "Costes a precios de API.",
        ],
    ),
    (
        "mode_reported",
        [
            "Стоимость — как сообщают сами инструменты.",
            "Costs are as reported by the tools.",
            "Kosten wie von den Tools gemeldet.",
            "Costes según lo informado por las herramientas.",
        ],
    ),
    (
        "mode_best",
        [
            "Стоимость — как сообщают инструменты, иначе по ценам API.",
            "Costs are as reported by the tools, else at API prices.",
            "Kosten wie von den Tools gemeldet, sonst zu API-Preisen.",
            "Costes según las herramientas o, si no, a precios de API.",
        ],
    ),
    (
        "footer",
        [
            "Создано локально в MyAIStats. Промптов и кода здесь нет.",
            "Made locally by MyAIStats. No prompts or code are included.",
            "Lokal von MyAIStats erstellt. Enthält keine Prompts und keinen Code.",
            "Creado localmente por MyAIStats. No incluye prompts ni código.",
        ],
    ),
    (
        "summary",
        [
            "{tokens} токенов · {cost} ({change} к прошлой неделе)",
            "{tokens} tokens · {cost} ({change} vs the week before)",
            "{tokens} Tokens · {cost} ({change} gegenüber der Vorwoche)",
            "{tokens} tokens · {cost} ({change} frente a la semana anterior)",
        ],
    ),
    ("d0", ["Пн", "Mon", "Mo", "lun"]),
    ("d1", ["Вт", "Tue", "Di", "mar"]),
    ("d2", ["Ср", "Wed", "Mi", "mié"]),
    ("d3", ["Чт", "Thu", "Do", "jue"]),
    ("d4", ["Пт", "Fri", "Fr", "vie"]),
    ("d5", ["Сб", "Sat", "Sa", "sáb"]),
    ("d6", ["Вс", "Sun", "So", "dom"]),
];

fn idx(lang: &str) -> usize {
    match lang {
        "ru" => 0,
        "de" => 2,
        "es" => 3,
        _ => 1,
    }
}

/// Text for `key` in `lang` with `{name}` placeholders filled.
pub fn tr(lang: &str, key: &str, args: &[(&str, &str)]) -> String {
    let mut s = TEXTS
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v[idx(lang)].to_string())
        .unwrap_or_else(|| key.to_string());
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

#[cfg(test)]
pub fn keys() -> impl Iterator<Item = (&'static str, [&'static str; 4])> {
    TEXTS.iter().copied()
}
