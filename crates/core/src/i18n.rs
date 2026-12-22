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
        "phone_title" => [
            "Статистика ИИ",
            "AI usage",
            "KI-Nutzung",
            "Uso de IA",
        ],
        "phone_updated" => [
            "Обновлено в",
            "Updated at",
            "Aktualisiert um",
            "Actualizado a las",
        ],
        "phone_readonly" => [
            "Только просмотр",
            "Read-only",
            "Nur Ansicht",
            "Solo lectura",
        ],
        "phone_incognito" => [
            "Инкогнито",
            "Incognito",
            "Inkognito",
            "Incógnito",
        ],
        "phone_today" => [
            "Сегодня",
            "Today",
            "Heute",
            "Hoy",
        ],
        "phone_week" => [
            "Эта неделя",
            "This week",
            "Diese Woche",
            "Esta semana",
        ],
        "phone_month" => [
            "Этот месяц",
            "This month",
            "Dieser Monat",
            "Este mes",
        ],
        "phone_tokens" => [
            "ток.",
            "tokens",
            "Tokens",
            "tokens",
        ],
        "phone_limits" => [
            "Лимиты",
            "Limits",
            "Limits",
            "Límites",
        ],
        "phone_no_limits" => [
            "Данных о лимитах нет.",
            "No limit data.",
            "Keine Limitdaten.",
            "No hay datos de límites.",
        ],
        "phone_resets" => [
            "сброс",
            "resets",
            "Reset",
            "se reinicia",
        ],
        "phone_last30" => [
            "Расходы за 30 дней",
            "Spend, last 30 days",
            "Ausgaben, letzte 30 Tage",
            "Gasto, últimos 30 días",
        ],
        "phone_tools" => [
            "Инструменты · 30 дней",
            "Tools · 30 days",
            "Tools · 30 Tage",
            "Herramientas · 30 días",
        ],
        "phone_models" => [
            "Модели · 30 дней",
            "Models · 30 days",
            "Modelle · 30 Tage",
            "Modelos · 30 días",
        ],
        "phone_projects" => [
            "Проекты · 30 дней",
            "Projects · 30 days",
            "Projekte · 30 Tage",
            "Proyectos · 30 días",
        ],
        "phone_sessions" => [
            "Последние сессии",
            "Recent sessions",
            "Letzte Sitzungen",
            "Sesiones recientes",
        ],
        "phone_refresh" => [
            "Обновить",
            "Refresh",
            "Aktualisieren",
            "Actualizar",
        ],
        "phone_disconnected" => [
            "Это устройство отключено. Отсканируйте новый QR-код в MyAIStats на компьютере: Настройки → Просмотр с телефона.",
            "This device was disconnected. Scan a new QR code in MyAIStats on your computer: Settings → Phone view.",
            "Dieses Gerät wurde getrennt. Scanne einen neuen QR-Code in MyAIStats auf deinem Computer: Einstellungen → Ansicht auf dem Handy.",
            "Este dispositivo se desconectó. Escanea un nuevo código QR en MyAIStats en tu ordenador: Ajustes → Vista en el móvil.",
        ],
        "phone_offline" => [
            "Компьютер не отвечает. MyAIStats запущен, а телефон в той же сети?",
            "The computer does not answer. Is MyAIStats running and is the phone on the same network?",
            "Der Computer antwortet nicht. Läuft MyAIStats und ist das Handy im selben Netzwerk?",
            "El ordenador no responde. ¿Está MyAIStats abierto y el móvil en la misma red?",
        ],
        "phone_not_paired" => [
            "Устройство не подключено. Отсканируйте QR-код в MyAIStats на компьютере: Настройки → Просмотр с телефона.",
            "This device is not connected. Scan the QR code in MyAIStats on your computer: Settings → Phone view.",
            "Dieses Gerät ist nicht verbunden. Scanne den QR-Code in MyAIStats auf deinem Computer: Einstellungen → Ansicht auf dem Handy.",
            "Este dispositivo no está conectado. Escanea el código QR en MyAIStats en tu ordenador: Ajustes → Vista en el móvil.",
        ],
        "phone_link_used" => [
            "Ссылка уже использована или устарела. Создайте новую на компьютере.",
            "This link was already used or has expired. Create a new one on your computer.",
            "Dieser Link wurde schon benutzt oder ist abgelaufen. Erstelle auf dem Computer einen neuen.",
            "Este enlace ya se usó o caducó. Crea uno nuevo en tu ordenador.",
        ],
        "phone_footer" => [
            "Данные с вашего компьютера, только для просмотра. Отключить устройства можно в настройках MyAIStats.",
            "Read-only data from your computer. Disconnect devices in MyAIStats settings.",
            "Nur lesbare Daten von deinem Computer. Geräte trennst du in den MyAIStats-Einstellungen.",
            "Datos de solo lectura de tu ordenador. Desconecta dispositivos en los ajustes de MyAIStats.",
        ],
        "phone_window_5h" => [
            "5 часов",
            "5 hours",
            "5 Stunden",
            "5 horas",
        ],
        "phone_window_weekly" => [
            "Неделя",
            "Weekly",
            "Woche",
            "Semanal",
        ],
        "phone_no_project" => [
            "Без проекта",
            "No project",
            "Kein Projekt",
            "Sin proyecto",
        ],
        "phone_loading" => [
            "Загрузка…",
            "Loading…",
            "Lädt…",
            "Cargando…",
        ],
        "today" => [
            "Сегодня: {tokens} токенов · {cost}",
            "Today: {tokens} tokens · {cost}",
            "Heute: {tokens} Tokens · {cost}",
            "Hoy: {tokens} tokens · {cost}",
        ],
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
        "limit_full_title" => [
            "{tool} {window}: лимит исчерпан",
            "{tool} {window}: limit reached",
            "{tool} {window}: Limit erreicht",
            "{tool} {window}: límite alcanzado",
        ],
        "eta_title" => [
            "{tool} {window}: лимит закончится {time}",
            "{tool} {window} runs out {time}",
            "{tool} {window} ist {time} aufgebraucht",
            "{tool} {window} se agotará {time}",
        ],
        "eta_body" => [
            "При нынешнем темпе ({rate}% в час). Сейчас использовано {pct}%. {reset}",
            "At the current pace ({rate}% an hour). {pct}% used now. {reset}",
            "Beim aktuellen Tempo ({rate} % pro Stunde). Jetzt {pct} % verbraucht. {reset}",
            "Al ritmo actual ({rate} % por hora). Ahora llevas el {pct} %. {reset}",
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
        "banked_expiring_title" => [
            "Сохранённый сброс сгорит через {dur}",
            "A saved reset runs out in {dur}",
            "Ein gespeicherter Reset verfällt in {dur}",
            "Un reinicio guardado caduca en {dur}",
        ],
        "banked_expiring_body" => [
            "«{label}»: не использовано {left}. После {time} он пропадёт.",
            "“{label}”: {left} unused. It is gone after {time}.",
            "„{label}“: {left} ungenutzt. Nach {time} verfällt er.",
            "«{label}»: {left} sin usar. Después de las {time} se pierde.",
        ],
        "spend_hint_title" => [
            "{tool} {window}: {pct}% — пора потратить сброс?",
            "{tool} {window}: {pct}% — time for a saved reset?",
            "{tool} {window}: {pct} % — Zeit für einen gespeicherten Reset?",
            "{tool} {window}: {pct} % — ¿hora de un reinicio guardado?",
        ],
        "spend_hint_body" => [
            "До планового сброса ещё {dur}, а сохранённых сбросов доступно: {count}. Когда окно закончится, потратьте один.",
            "The window resets on its own in {dur}, and you have {count} saved resets. Spend one when it runs out.",
            "Das Fenster setzt sich erst in {dur} zurück, und Sie haben {count} gespeicherte Resets. Nutzen Sie einen, wenn es voll ist.",
            "La ventana se reinicia sola en {dur} y tienes {count} reinicios guardados. Usa uno cuando se agote.",
        ],
        "unscheduled_title" => [
            "{tool} {window}: внеплановый сброс",
            "{tool} {window}: unscheduled reset",
            "{tool} {window}: außerplanmäßiger Reset",
            "{tool} {window}: reinicio imprevisto",
        ],
        "unscheduled_body" => [
            "Окно сброшено раньше срока: было {before}%, стало {after}%. Сохранённые сбросы не тратились.",
            "The window reset early: {before}% before, {after}% now. No saved reset was spent.",
            "Das Fenster wurde früher zurückgesetzt: vorher {before} %, jetzt {after} %. Kein gespeicherter Reset wurde verbraucht.",
            "La ventana se reinició antes de tiempo: antes {before} %, ahora {after} %. No se gastó ningún reinicio guardado.",
        ],
        "burn_hint" => [
            "сброс через {dur}, а использовано {pct}%: запустите тяжёлую задачу сейчас",
            "resets in {dur} with {pct}% used: start a heavy task now",
            "Reset in {dur} bei {pct} % Nutzung: Starten Sie jetzt eine große Aufgabe",
            "se reinicia en {dur} con el {pct} % usado: lanza ahora una tarea pesada",
        ],
        "tray_saved" => [
            "Сохранённые сбросы: {count}",
            "Saved resets: {count}",
            "Gespeicherte Resets: {count}",
            "Reinicios guardados: {count}",
        ],
        "tray_saved_expiring" => [
            "Сохранённые сбросы: {count} · ближайший сгорит {time}",
            "Saved resets: {count} · next runs out {time}",
            "Gespeicherte Resets: {count} · nächster verfällt {time}",
            "Reinicios guardados: {count} · el próximo caduca {time}",
        ],
        "fallback_line" => [
            "Claude: лимиты из статус-строки — {reason}",
            "Claude: limits from the status line — {reason}",
            "Claude: Limits aus der Statuszeile — {reason}",
            "Claude: límites de la línea de estado — {reason}",
        ],
        "fallback_signed_out" => [
            "нет входа в Claude Code",
            "not signed in to Claude Code",
            "nicht bei Claude Code angemeldet",
            "sin sesión en Claude Code",
        ],
        "fallback_expired" => ["вход истёк", "the login expired", "die Anmeldung ist abgelaufen", "la sesión caducó"],
        "fallback_forbidden" => [
            "вход не даёт доступа к лимитам",
            "the login may not read limits",
            "die Anmeldung darf keine Limits lesen",
            "la sesión no puede leer los límites",
        ],
        "fallback_rate_limited" => [
            "Anthropic ограничил запросы",
            "Anthropic is rate limiting",
            "Anthropic drosselt Anfragen",
            "Anthropic limita las peticiones",
        ],
        "fallback_http" => ["Anthropic ответил ошибкой", "Anthropic returned an error", "Anthropic meldet einen Fehler", "Anthropic devolvió un error"],
        "fallback_network" => ["нет связи с Anthropic", "Anthropic is unreachable", "Anthropic nicht erreichbar", "no se puede contactar con Anthropic"],
        "fallback_format" => [
            "ответ Anthropic изменился",
            "Anthropic's answer changed",
            "Antwort von Anthropic hat sich geändert",
            "la respuesta de Anthropic cambió",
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
        "update_title" => [
            "Доступна MyAIStats {version}",
            "MyAIStats {version} is available",
            "MyAIStats {version} ist verfügbar",
            "MyAIStats {version} está disponible",
        ],
        "update_body" => [
            "У вас {current}. Скачать: Настройки → О приложении.",
            "You have {current}. Download it from Settings → About.",
            "Sie haben {current}. Download unter Einstellungen → Über.",
            "Tienes la {current}. Descárgala en Ajustes → Acerca de.",
        ],
        "session_end_title" => [
            "Сессия завершена: {tool} · {project}",
            "Session finished: {tool} · {project}",
            "Sitzung beendet: {tool} · {project}",
            "Sesión terminada: {tool} · {project}",
        ],
        "session_end_body" => [
            "{cost} · {tokens} токенов · {duration} (активно {active})",
            "{cost} · {tokens} tokens · {duration} ({active} active)",
            "{cost} · {tokens} Tokens · {duration} ({active} aktiv)",
            "{cost} · {tokens} tokens · {duration} ({active} activa)",
        ],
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

/// Short weekday name, Monday = 0.
pub fn weekday_short(lang: &str, i: usize) -> &'static str {
    const NAMES: [[&str; 7]; 4] = [
        ["пн", "вт", "ср", "чт", "пт", "сб", "вс"],
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        ["Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa.", "So."],
        ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"],
    ];
    NAMES[idx(lang)][i % 7]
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
        "ollama" => "Ollama".into(),
        "lmstudio" => "LM Studio".into(),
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
            "limit_full_title",
            "eta_title",
            "eta_body",
            "reset_at",
            "reset_title",
            "reset_body",
            "budget_title",
            "budget_body",
            "banked_expiring_title",
            "banked_expiring_body",
            "spend_hint_title",
            "spend_hint_body",
            "unscheduled_title",
            "unscheduled_body",
            "burn_hint",
            "tray_saved",
            "tray_saved_expiring",
            "fallback_line",
            "fallback_signed_out",
            "fallback_expired",
            "fallback_forbidden",
            "fallback_rate_limited",
            "fallback_http",
            "fallback_network",
            "fallback_format",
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
            "session_end_title",
            "session_end_body",
            "update_title",
            "update_body",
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
