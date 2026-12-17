//! App settings (one JSON blob in the `setting` table) and the Sources screen model.

use std::collections::HashMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db::Db;
use crate::env::{Env, ExtraPath};
use crate::pricing::fetch;
use crate::query::CostMode;
use crate::scanner::{plan_roots, ScanReport, ScanSettings};
use crate::sources;

pub const SETTINGS_KEY: &str = "app.settings";
pub const SCAN_KEY: &str = "scan.settings";
/// Set once settings were saved by a version where the Claude limits request is on by default.
/// Settings saved before that kept the old opt-in default (off), so loading them without this key
/// turns the request on once; a later "off" is saved together with this key and sticks.
const CLAUDE_LIMITS_DEFAULT_KEY: &str = "settings.claude_limits_default_on";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AppSettings {
    /// `system`, `ru`, `en`, `de` or `es`.
    pub language: String,
    /// `system`, `dark`, `light`, `neon`, `terminal` or `pastel`.
    pub theme: String,
    /// Custom accent colour (`#rrggbb`); empty = the theme's own accent.
    pub accent: String,
    /// Incognito (F18): mask project names, paths, machine names, session ids, commit subjects
    /// and notes in everything the app shows. Display only; stored data is never changed.
    pub incognito: bool,
    /// IANA name; empty = system time zone.
    pub timezone: String,
    pub week_starts_monday: bool,
    /// Display currency code; costs are stored in USD.
    pub currency: String,
    /// Units of `currency` per USD.
    pub currency_rate: f64,
    pub cost_mode: CostMode,
    /// Daily LiteLLM price list download (on by default).
    pub price_download: bool,
    pub reduce_motion: bool,
    pub launch_at_login: bool,
    pub close_to_tray: bool,
    pub notify_limits: bool,
    /// Percent at which a limit warning fires.
    pub limit_threshold: f64,
    pub notify_budgets: bool,
    /// Ask Anthropic for Claude plan limits with the Claude Code or Claude app login (network, on by default; does
    /// nothing without a login).
    pub claude_oauth_limits: bool,
    /// Ask Anthropic for the totals of Claude Code sessions that run in the cloud (claude.ai/code,
    /// GitHub, the Claude app) with the Claude Code or Claude app login (network, on by default; does nothing
    /// without a login).
    pub claude_cloud_sessions: bool,
    /// Opt-in: count Codex cloud tasks with Codex CLI's ChatGPT login.
    pub codex_cloud_tasks: bool,
    /// Opt-in: query the local Antigravity language server for quota (localhost only).
    pub antigravity_rpc: bool,
    /// Opt-in: record Ollama requests through a proxy on 127.0.0.1:`local_ollama_port` that
    /// forwards to `local_ollama_upstream` (numbers only, see `core::local`).
    pub local_ollama: bool,
    pub local_ollama_port: u16,
    pub local_ollama_upstream: String,
    /// Opt-in: the same for LM Studio.
    pub local_lmstudio: bool,
    pub local_lmstudio_port: u16,
    pub local_lmstudio_upstream: String,
    /// Opt-in: a read-only page for a phone on the local network (`core::phone`), on
    /// `phone_port`; pairing links stay valid `phone_link_minutes`.
    pub phone_view: bool,
    pub phone_port: u16,
    pub phone_link_minutes: u32,
    /// Opt-in: look for a new release on GitHub once a day.
    pub update_check: bool,
    /// Notify when a limit window resets.
    pub notify_resets: bool,
    /// Notify about saved resets (one about to run out, a good moment to spend one) and about
    /// unscheduled resets.
    pub notify_saved_resets: bool,
    /// Window percent from which spending a saved reset is suggested.
    pub reset_hint_pct: f64,
    /// Warn this many minutes before a 5-hour window runs out at the current pace (0 = off).
    pub eta_lead_5h_minutes: u32,
    /// Warn this many hours before a weekly window runs out at the current pace (0 = off).
    pub eta_lead_weekly_hours: u32,
    /// Notify about unusual spend (at most once a day per tool).
    pub notify_anomalies: bool,
    /// Notify when a session's context grows too large (once per session).
    pub notify_context: bool,
    /// Notify when an achievement is unlocked.
    pub notify_achievements: bool,
    /// When a session ends (15 minutes without a request), notify its cost, tokens and length.
    pub notify_session_end: bool,
    /// Sessions with less active time than this (minutes) are not reported.
    pub session_end_min_minutes: u32,
    /// No notifications between `quiet_start` and `quiet_end` (local hours, 0–23).
    pub quiet_hours: bool,
    pub quiet_start: u8,
    pub quiet_end: u8,
    /// Days below this spend (USD) are never flagged as unusual.
    pub anomaly_min_usd: f64,
    /// Share of the context window (percent) that flags a session.
    pub context_warn_pct: f64,
    /// Model id → context window in tokens, overriding the price catalog.
    pub context_overrides: HashMap<String, i64>,
    /// Status-line helper: warn when the session cost passes this (USD, 0 = never).
    pub statusline_warn_usd: f64,
    /// Status-line helper: print warnings at all.
    pub statusline_warnings: bool,
    /// MCP server: warn when today's spend passes this (USD, 0 = never). Sessions use
    /// `statusline_warn_usd`.
    pub day_warn_usd: f64,
    /// Savings: a request is "simple" up to this many output tokens…
    pub savings_simple_output: i64,
    /// …and this many prompt tokens.
    pub savings_simple_prompt: i64,
    /// Link sessions to git commits in their project folders (read-only, local).
    pub git_link: bool,
    /// Do not store commit subjects (only hash, time and line counts).
    pub git_hide_subjects: bool,
    /// Replace project names with "Project A", "Project B"… in every export (Wrapped cards,
    /// reports, data files).
    pub export_hide_projects: bool,
    /// Build a weekly report (F11).
    pub weekly_report: bool,
    /// Weekday the report is built on (0 = Monday … 6 = Sunday) and the local hour.
    pub report_day: u8,
    pub report_hour: u8,
    /// Folder the report files are written to; empty = in the app only.
    pub report_folder: String,
    /// README card (F8): theme, whether to show the cost, the file it is saved to and whether
    /// it is regenerated there once a day.
    pub card_theme: crate::card::CardTheme,
    pub card_show_cost: bool,
    pub card_path: String,
    pub card_auto: bool,
    /// City view (F5): metric and scale of the buildings, STL plate length in mm and whether the
    /// year is raised on the plate.
    pub city_metric: crate::city::CityMetric,
    pub city_scale: crate::city::CityScale,
    pub city_length_mm: f64,
    pub city_year_text: bool,
    /// First-run onboarding finished.
    pub onboarded: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "system".into(),
            theme: "dark".into(),
            accent: String::new(),
            incognito: false,
            timezone: String::new(),
            week_starts_monday: true,
            currency: "USD".into(),
            currency_rate: 1.0,
            cost_mode: CostMode::Api,
            price_download: true,
            reduce_motion: false,
            launch_at_login: false,
            close_to_tray: true,
            notify_limits: true,
            limit_threshold: 80.0,
            notify_budgets: true,
            claude_oauth_limits: true,
            claude_cloud_sessions: true,
            codex_cloud_tasks: false,
            antigravity_rpc: false,
            local_ollama: false,
            local_ollama_port: 11435,
            local_ollama_upstream: "http://127.0.0.1:11434".into(),
            local_lmstudio: false,
            local_lmstudio_port: 1235,
            local_lmstudio_upstream: "http://127.0.0.1:1234".into(),
            phone_view: false,
            phone_port: 47321,
            phone_link_minutes: 10,
            notify_resets: false,
            notify_saved_resets: true,
            notify_session_end: true,
            update_check: false,
            session_end_min_minutes: 5,
            reset_hint_pct: 85.0,
            eta_lead_5h_minutes: 30,
            eta_lead_weekly_hours: 12,
            notify_anomalies: true,
            notify_context: true,
            notify_achievements: true,
            quiet_hours: false,
            quiet_start: 22,
            quiet_end: 8,
            anomaly_min_usd: 5.0,
            context_warn_pct: 60.0,
            context_overrides: HashMap::new(),
            statusline_warn_usd: 5.0,
            statusline_warnings: true,
            day_warn_usd: 0.0,
            savings_simple_output: 600,
            savings_simple_prompt: 30_000,
            git_link: true,
            git_hide_subjects: false,
            export_hide_projects: false,
            weekly_report: true,
            report_day: 6,
            report_hour: 20,
            report_folder: String::new(),
            card_theme: crate::card::CardTheme::Auto,
            card_show_cost: true,
            card_path: String::new(),
            card_auto: false,
            city_metric: crate::city::CityMetric::Tokens,
            city_scale: crate::city::CityScale::Linear,
            city_length_mm: 180.0,
            city_year_text: true,
            onboarded: false,
        }
    }
}

impl AppSettings {
    pub fn load(db: &Db) -> Self {
        let mut s: AppSettings = db
            .get_setting(SETTINGS_KEY)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default();
        s.price_download = fetch::download_enabled(db);
        if !matches!(db.get_setting(CLAUDE_LIMITS_DEFAULT_KEY), Ok(Some(_))) {
            s.claude_oauth_limits = true;
        }
        s
    }

    pub fn save(&self, db: &Db) -> Result<()> {
        let mut s = self.clone();
        if !(s.currency_rate.is_finite() && s.currency_rate > 0.0) {
            s.currency_rate = 1.0;
        }
        s.limit_threshold = s.limit_threshold.clamp(1.0, 100.0);
        s.reset_hint_pct = if s.reset_hint_pct.is_finite() {
            s.reset_hint_pct.clamp(50.0, 100.0)
        } else {
            85.0
        };
        s.context_warn_pct = s.context_warn_pct.clamp(10.0, 100.0);
        s.eta_lead_5h_minutes = s.eta_lead_5h_minutes.min(240);
        s.eta_lead_weekly_hours = s.eta_lead_weekly_hours.min(96);
        s.city_length_mm = if s.city_length_mm.is_finite() {
            s.city_length_mm.clamp(40.0, 500.0)
        } else {
            180.0
        };
        s.report_day = s.report_day.min(6);
        s.session_end_min_minutes = s.session_end_min_minutes.min(240);
        s.report_hour = s.report_hour.min(23);
        s.savings_simple_output = s.savings_simple_output.clamp(1, 100_000);
        s.savings_simple_prompt = s.savings_simple_prompt.clamp(1, 2_000_000);
        s.quiet_start %= 24;
        s.quiet_end %= 24;
        if !(s.anomaly_min_usd.is_finite() && s.anomaly_min_usd >= 0.0) {
            s.anomaly_min_usd = 5.0;
        }
        if !(s.statusline_warn_usd.is_finite() && s.statusline_warn_usd >= 0.0) {
            s.statusline_warn_usd = 5.0;
        }
        if !(s.day_warn_usd.is_finite() && s.day_warn_usd >= 0.0) {
            s.day_warn_usd = 0.0;
        }
        db.set_setting(SETTINGS_KEY, &serde_json::to_string(&s)?)?;
        db.set_setting(CLAUDE_LIMITS_DEFAULT_KEY, "1")?;
        db.set_setting(
            fetch::SETTING_DOWNLOAD,
            if s.price_download { "true" } else { "false" },
        )?;
        Ok(())
    }

    /// UI language for texts made outside the UI (tray, notifications, reports).
    pub fn lang(&self) -> &str {
        match self.language.as_str() {
            l @ ("ru" | "en" | "de" | "es") => l,
            _ => crate::i18n::system_language(),
        }
    }

    /// Is `local_hour` inside the quiet hours?
    pub fn is_quiet(&self, local_hour: u8) -> bool {
        if !self.quiet_hours || self.quiet_start == self.quiet_end {
            return false;
        }
        if self.quiet_start < self.quiet_end {
            (self.quiet_start..self.quiet_end).contains(&local_hour)
        } else {
            local_hour >= self.quiet_start || local_hour < self.quiet_end
        }
    }

    /// Effective IANA time zone.
    pub fn tz_name(&self) -> String {
        if self.timezone.is_empty() {
            crate::tz::Bucketer::system_tz_name()
        } else {
            self.timezone.clone()
        }
    }
}

pub fn load_scan_settings(db: &Db) -> ScanSettings {
    db.get_setting(SCAN_KEY)
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

pub fn save_scan_settings(db: &Db, s: &ScanSettings) -> Result<()> {
    db.set_setting(SCAN_KEY, &serde_json::to_string(s)?)
}

// ------------------------------------------------------------------------------- sources screen

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RootInfo {
    pub path: String,
    pub machine: String,
    pub exists: bool,
    pub user_added: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileError {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LastScan {
    pub files_seen: u64,
    pub files_parsed: u64,
    pub events: u64,
    pub skipped: u64,
    pub warnings: Vec<String>,
    pub used_sqlite_copy: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub beta: bool,
    pub import_only: bool,
    pub subscription_billed: bool,
    pub enabled: bool,
    pub roots: Vec<RootInfo>,
    pub files: i64,
    pub events: i64,
    pub tokens: i64,
    pub last_event_ts: Option<i64>,
    pub errors: Vec<FileError>,
    pub last_scan: Option<LastScan>,
}

/// Everything the Sources screen shows. Imported `custom:*` sources are listed after the
/// built-in ones.
pub fn sources_overview(
    db: &Db,
    env: &Env,
    report: Option<&ScanReport>,
) -> Result<Vec<SourceInfo>> {
    let scan = load_scan_settings(db);
    // Roots of every source, enabled or not.
    let mut all_on = scan.clone();
    for s in sources::all_sources() {
        all_on
            .sources
            .entry(s.id().to_string())
            .or_default()
            .enabled = Some(true);
    }
    let mut roots: HashMap<String, Vec<RootInfo>> = HashMap::new();
    for r in plan_roots(env, &all_on) {
        roots.entry(r.source.clone()).or_default().push(RootInfo {
            exists: r.path.exists(),
            path: r.path.to_string_lossy().into_owned(),
            machine: r.machine,
            user_added: r.user_added,
        });
    }
    let mut files: HashMap<String, i64> = HashMap::new();
    let mut st = db
        .conn
        .prepare("SELECT source, count(*) FROM source_file GROUP BY source")?;
    for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (k, v) = row?;
        files.insert(k, v);
    }
    let mut errors: HashMap<String, Vec<FileError>> = HashMap::new();
    let mut st = db.conn.prepare(
        "SELECT source, path, last_error FROM source_file WHERE last_error IS NOT NULL AND last_error != '' ORDER BY source, path",
    )?;
    for row in st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })? {
        let (src, path, message) = row?;
        let v = errors.entry(src).or_default();
        if v.len() < 20 {
            v.push(FileError { path, message });
        }
    }
    // Rollup and session tables are small; the event table is not touched.
    let mut stats: Vec<(String, i64, i64, Option<i64>)> = Vec::new();
    let mut st = db.conn.prepare(
        "SELECT r.source, r.events, r.tokens, (SELECT max(end_ts) FROM session s WHERE s.source = r.source)
         FROM (SELECT source, sum(events) AS events,
                      sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h) AS tokens
               FROM daily_rollup GROUP BY source) r",
    )?;
    for row in st.query_map([], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get::<_, Option<i64>>(2)?.unwrap_or(0),
            r.get(3)?,
        ))
    })? {
        stats.push(row?);
    }
    let stat = |id: &str| stats.iter().find(|s| s.0 == id).cloned();
    let last = |id: &str| {
        report
            .and_then(|r| r.sources.iter().find(|d| d.source == id))
            .map(|d| LastScan {
                files_seen: d.files_seen,
                files_parsed: d.files_parsed,
                events: d.events,
                skipped: d.skipped.total(),
                warnings: d.warnings.clone(),
                used_sqlite_copy: d.used_sqlite_copy,
            })
    };
    let mut out = Vec::new();
    for s in sources::all_sources() {
        let id = s.id().to_string();
        let st = stat(&id);
        out.push(SourceInfo {
            name: s.display_name().into(),
            beta: s.is_beta(),
            import_only: s.is_import_only(),
            subscription_billed: s.subscription_billed(),
            enabled: scan.is_enabled(s.as_ref()),
            roots: roots.remove(&id).unwrap_or_default(),
            files: files.get(&id).copied().unwrap_or(0),
            events: st.as_ref().map_or(0, |x| x.1),
            tokens: st.as_ref().map_or(0, |x| x.2),
            last_event_ts: st.and_then(|x| x.3),
            errors: errors.remove(&id).unwrap_or_default(),
            last_scan: last(&id),
            id,
        });
    }
    for (id, events, tokens, last_ts) in stats.into_iter().filter(|s| s.0.starts_with("custom:")) {
        out.push(SourceInfo {
            name: id.trim_start_matches("custom:").to_string(),
            beta: false,
            import_only: true,
            subscription_billed: false,
            enabled: true,
            roots: Vec::new(),
            files: 0,
            events,
            tokens,
            last_event_ts: last_ts,
            errors: Vec::new(),
            last_scan: None,
            id,
        });
    }
    Ok(out)
}

pub fn set_source_enabled(db: &Db, source: &str, enabled: bool) -> Result<()> {
    let mut s = load_scan_settings(db);
    s.sources.entry(source.to_string()).or_default().enabled = Some(enabled);
    save_scan_settings(db, &s)
}

pub fn add_source_path(db: &Db, source: &str, path: &str, machine: Option<String>) -> Result<()> {
    let mut s = load_scan_settings(db);
    let e = s.sources.entry(source.to_string()).or_default();
    let p = ExtraPath {
        path: path.into(),
        machine: machine.filter(|m| !m.is_empty()),
    };
    if !e.extra_paths.contains(&p) {
        e.extra_paths.push(p);
    }
    save_scan_settings(db, &s)
}

pub fn remove_source_path(db: &Db, source: &str, path: &str) -> Result<()> {
    let mut s = load_scan_settings(db);
    if let Some(e) = s.sources.get_mut(source) {
        e.extra_paths.retain(|p| p.path.to_string_lossy() != path);
    }
    save_scan_settings(db, &s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_limits_turn_on_once_for_old_settings() {
        let db = Db::open_in_memory().unwrap();
        // Saved by 0.2: the request was an opt-in, stored as off.
        db.set_setting(
            SETTINGS_KEY,
            r#"{"theme":"light","claudeOauthLimits":false}"#,
        )
        .unwrap();
        let mut s = AppSettings::load(&db);
        assert!(s.claude_oauth_limits);
        assert_eq!(s.theme, "light");
        // Turned off afterwards: stays off.
        s.claude_oauth_limits = false;
        s.save(&db).unwrap();
        assert!(!AppSettings::load(&db).claude_oauth_limits);
    }

    #[test]
    fn settings_roundtrip_and_defaults() {
        let db = Db::open_in_memory().unwrap();
        let s = AppSettings::load(&db);
        assert_eq!(s.theme, "dark");
        assert!(s.price_download && s.claude_oauth_limits && s.claude_cloud_sessions);
        assert!(!s.antigravity_rpc && !s.update_check && !s.codex_cloud_tasks);
        assert!(!s.local_ollama && !s.local_lmstudio && !s.phone_view);
        let mut s2 = s.clone();
        s2.language = "ru".into();
        s2.price_download = false;
        s2.currency_rate = -3.0;
        s2.save(&db).unwrap();
        let s3 = AppSettings::load(&db);
        assert_eq!(
            (s3.language.as_str(), s3.price_download, s3.currency_rate),
            ("ru", false, 1.0)
        );
        assert!(!fetch::download_enabled(&db));
        // Unknown and missing fields fall back to defaults.
        db.set_setting(SETTINGS_KEY, r#"{"theme":"light","bogus":1}"#)
            .unwrap();
        let s4 = AppSettings::load(&db);
        assert_eq!((s4.theme.as_str(), s4.week_starts_monday), ("light", true));
    }

    #[test]
    fn source_toggles_and_paths() {
        let db = Db::open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let env = Env::with_home(dir.path(), crate::env::Os::Linux);
        set_source_enabled(&db, "codex", false).unwrap();
        add_source_path(
            &db,
            "claude_code",
            "/srv/logs/claude",
            Some("server".into()),
        )
        .unwrap();
        add_source_path(
            &db,
            "claude_code",
            "/srv/logs/claude",
            Some("server".into()),
        )
        .unwrap();
        let o = sources_overview(&db, &env, None).unwrap();
        let codex = o.iter().find(|s| s.id == "codex").unwrap();
        assert!(!codex.enabled);
        let cc = o.iter().find(|s| s.id == "claude_code").unwrap();
        assert_eq!(cc.roots.iter().filter(|r| r.user_added).count(), 1);
        remove_source_path(&db, "claude_code", "/srv/logs/claude").unwrap();
        let o = sources_overview(&db, &env, None).unwrap();
        assert!(o
            .iter()
            .find(|s| s.id == "claude_code")
            .unwrap()
            .roots
            .iter()
            .all(|r| !r.user_added));
    }
}
