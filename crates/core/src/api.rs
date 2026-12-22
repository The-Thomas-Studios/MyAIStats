//! One entry point for the UI: `Core::call(cmd, args)`. The Tauri shell exposes it as a single
//! command, and the dev bridge example serves it over localhost HTTP so the UI can run in a
//! plain browser against real or demo data.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ts_rs::TS;

use crate::achievements;
use crate::alerts::{self, Notice, TrayInfo};
use crate::card;
use crate::city;
use crate::data::{self, DataFormat, Dataset};
use crate::db::{Db, RowCtx};
use crate::env::Env;
use crate::gifenc;
use crate::import::{self, Mapping};
use crate::incognito::Mask;
use crate::interop;
use crate::pricing::{fetch, Price, PriceBook};
use crate::query::{
    self, Budget, Calendar, CostMode, Dimension, Filters, Granularity, Metric, SessionQuery,
    Subscription,
};
use crate::report;
use crate::resets;
use crate::scanner::{self, Progress, ScanCtx, ScanReport};
use crate::settings::{self, AppSettings};
use crate::statusline::{self, HelperConfig, HelperTool, InstallPlan};
use crate::tz::Bucketer;
use crate::wrapped;
use crate::{anomaly, compare, context, forecast, git, savings, tags};

/// A supported language from the request, else the settings language.
fn pick_lang<'a>(lang: Option<&'a str>, s: &'a AppSettings) -> &'a str {
    match lang {
        Some(l) if crate::i18n::LANGS.contains(&l) => l,
        _ => s.lang(),
    }
}

/// Commands whose answers are configuration that the UI sends back as it is (paths, settings):
/// incognito leaves them alone.
const UNMASKED: &[&str] = &[
    "settings_get",
    "settings_set",
    "sources",
    "source_set_enabled",
    "source_add_path",
    "source_remove_path",
    "source_forget",
    "plugins",
    "plugin_add",
    "plugin_set_enabled",
    "plugin_add_folder",
    "plugin_remove_folder",
    "plugin_remove",
    "statusline_status",
    "statusline_plan",
    "statusline_install",
    "statusline_uninstall",
    "mcp_status",
    "mcp_plan",
    "mcp_install",
    "mcp_uninstall",
    "backup_list",
    "backup_create",
    "backup_restore",
    "price_overrides",
    "price_lookup",
    "price_override_set",
    "price_override_delete",
    "gif_encode",
    "update_status",
    "update_check_now",
    "update_open",
    "cloud_status",
    "local_status",
    "phone_status",
    "phone_link",
    "phone_disconnect_all",
    "phone_summary",
    "phone_page",
];

/// Arguments of every command; each command reads the fields it needs.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Args {
    filters: Filters,
    mode: Option<CostMode>,
    granularity: Option<Granularity>,
    dimension: Option<Dimension>,
    metric: Option<Metric>,
    top: Option<usize>,
    year: Option<i32>,
    month: Option<u32>,
    frames: Option<Vec<String>>,
    delays: Option<Vec<u16>>,
    dataset: Option<Dataset>,
    format: Option<DataFormat>,
    all: Option<bool>,
    week: Option<String>,
    /// UI language for rendered text (falls back to the settings language).
    lang: Option<String>,
    theme: Option<card::CardTheme>,
    show_cost: Option<bool>,
    #[serde(rename = "cityMetric")]
    metric_city: Option<city::CityMetric>,
    scale: Option<city::CityScale>,
    target: Option<String>,
    /// `what_if`: re-price only this model (others keep their actual cost).
    from_model: Option<String>,
    query: Option<SessionQuery>,
    source: Option<String>,
    session_id: Option<String>,
    id: Option<i64>,
    budget: Option<Budget>,
    subscription: Option<Subscription>,
    settings: Option<AppSettings>,
    enabled: Option<bool>,
    path: Option<String>,
    machine: Option<String>,
    mapping: Option<Mapping>,
    force: Option<bool>,
    model: Option<String>,
    price: Option<Price>,
    day: Option<i64>,
    tool: Option<String>,
    plan: Option<InstallPlan>,
    mcp_plan: Option<crate::mcp::install::InstallPlan>,
    tag: Option<tags::Tag>,
    rule: Option<tags::TagRule>,
    keys: Option<Vec<tags::SessionKey>>,
    add: Option<Vec<i64>>,
    remove: Option<Vec<i64>>,
    note: Option<String>,
    compare_mode: Option<compare::CompareMode>,
    compare_range: Option<compare::DayRange>,
    /// File content (the browser has no file paths).
    text: Option<String>,
    name: Option<String>,
    export_format: Option<interop::ExportFormat>,
    /// Plugin id.
    plugin: Option<String>,
    /// `.wasm` file content, base64 (the browser has no file paths).
    wasm_base64: Option<String>,
    /// Limit window id (`5h`, `weekly`, …).
    window: Option<String>,
    /// Reset kind filter: `scheduled`, `unscheduled` or `banked`.
    kind: Option<String>,
    /// Length of a look-back period in days.
    days: Option<i64>,
}

/// Result of one background tick.
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TickOutput {
    /// Notifications to show now (already marked as sent).
    pub notices: Vec<Notice>,
    pub tray: TrayInfo,
    /// New limit snapshots were stored (the UI should refresh limits).
    pub limits_changed: bool,
    /// Requests to local models were stored (the UI should refresh).
    pub data_changed: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppInfo {
    pub version: String,
    pub db_path: String,
    pub events: i64,
    pub timezone: String,
    pub today: i64,
    pub now: i64,
    pub scanning: bool,
    pub demo: bool,
    /// Portable mode (F24): data lives next to the program; autostart is unavailable and the
    /// status line / MCP paths point to that folder.
    pub portable: bool,
    pub price_models: usize,
    pub prices_fetched_at: Option<i64>,
    pub prices_error: Option<String>,
}

pub struct Core {
    /// Writer connection: scans, imports, settings.
    pub(crate) write: Mutex<Db>,
    /// Reader connection (WAL), so dashboards stay responsive during a scan.
    read: Mutex<Db>,
    prices: RwLock<Arc<PriceBook>>,
    settings: RwLock<AppSettings>,
    report: Mutex<Option<ScanReport>>,
    scanning: AtomicBool,
    cancel: AtomicBool,
    pub env: Env,
    pub db_path: PathBuf,
    /// Fixed "now" (demo / screenshots).
    pub now_override: Option<i64>,
    /// Portable mode (set by the shell).
    pub portable: bool,
    /// Path of the `myaistats-statusline` sidecar (set by the shell).
    helper_exe: RwLock<Option<PathBuf>>,
    /// Path of the `myaistats-mcp` sidecar (set by the shell).
    mcp_exe: RwLock<Option<PathBuf>>,
    /// WebAssembly plugin host, created on first use.
    #[cfg(feature = "plugins")]
    plugins: Mutex<Option<crate::plugins::Registry>>,
    /// When estimated limits were last stored.
    /// Last time achievements were synced (UTC ms).
    last_achievements: Mutex<i64>,
    /// Local day the README card was last regenerated automatically.
    last_card: Mutex<i64>,
    /// Last savings result: (filters JSON, database version) → result.
    savings_cache: Mutex<Option<(String, i64, Value)>>,
    /// Answers of the slow full-history commands (agents page, active hours): key → (database
    /// version, answer). Emptied when it grows past `HEAVY_CACHE_MAX`.
    heavy_cache: Mutex<HashMap<String, (i64, Value)>>,
    /// Last git sync (UTC ms).
    git_synced_at: Mutex<i64>,
    /// Last code-survival pass (UTC ms).
    survival_at: Mutex<i64>,
    /// When logins were last read (accounts).
    accounts_at: Mutex<i64>,
    /// Local model proxies (Ollama, LM Studio); started only once the app calls
    /// [`Core::enable_local_proxies`].
    local: Mutex<crate::local::Runner>,
    local_on: std::sync::atomic::AtomicBool,
    /// Phone view server and pairing; runs only once the app calls [`Core::enable_phone_view`].
    phone: Mutex<crate::phone::State>,
    me: std::sync::OnceLock<std::sync::Weak<Core>>,
    /// Incognito alias tables, rebuilt when the sessions change: (version key, mask).
    mask_cache: Mutex<Option<(String, Arc<Mask>)>>,
    /// Incognito: shortened session id → full id, so ids shown can be sent back.
    short_sessions: Mutex<HashMap<String, String>>,
    /// Opened with [`Core::open_read_only`]: every write fails, `tick` does nothing.
    read_only: bool,
    /// Private copy of the database when it could only be read that way.
    _ro_copy: Option<tempfile::TempDir>,
}

/// Last error of the Claude limits opt-in (empty when the last request worked).
/// Cloud sessions request: last error, its kind, when it last worked and how many sessions with
/// usage it saw.
pub const CLOUD_ERROR: &str = "net.cloud_sessions.error";
pub const CLOUD_ERROR_KIND: &str = "net.cloud_sessions.error_kind";
pub const CLOUD_OK_AT: &str = "net.cloud_sessions.ok_at";
/// Sessions with usage in the last answer, and all cloud sessions in it.
pub const CLOUD_COUNT: &str = "net.cloud_sessions.count";
pub const CLOUD_LISTED: &str = "net.cloud_sessions.listed";
/// The cloud sessions list is asked for at most this often.
const CLOUD_EVERY_MS: i64 = 10 * 60_000;
/// Codex cloud tasks request (opt-in): the same four keys.
pub const CODEX_TASKS_ERROR: &str = "net.codex_tasks.error";
pub const CODEX_TASKS_ERROR_KIND: &str = "net.codex_tasks.error_kind";
pub const CODEX_TASKS_OK_AT: &str = "net.codex_tasks.ok_at";
const CODEX_TASKS_EVERY_MS: i64 = 30 * 60_000;

pub const CLAUDE_LIMITS_ERROR: &str = "net.claude_limits.error";
/// Kind of that error: `signed_out`, `expired`, `forbidden`, `rate_limited`, `http`, `network`, `format`.
pub const CLAUDE_LIMITS_ERROR_KIND: &str = "net.claude_limits.error_kind";
/// Last time the request worked (UTC ms).
pub const CLAUDE_LIMITS_OK_AT: &str = "net.claude_limits.ok_at";

/// Short machine-readable kind of a network error, for translated explanations.
pub fn net_error_kind(e: &crate::net::NetError) -> &'static str {
    use crate::net::NetError::*;
    match e {
        NotSignedIn(_) | TokenEncrypted => "signed_out",
        // Valid, but without the right this endpoint asks for.
        Unauthorized(403) => "forbidden",
        Expired | Unauthorized(_) => "expired",
        RateLimited(_) => "rate_limited",
        Http(_) => "http",
        Network(_) => "network",
        BadResponse(_) => "format",
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn to_value<T: Serialize>(v: T) -> Result<Value> {
    Ok(serde_json::to_value(v)?)
}

impl Core {
    pub fn open(db_path: &Path, env: Env) -> Result<Self> {
        let mut write = Db::open(db_path).with_context(|| format!("open {}", db_path.display()))?;
        let book = fetch::load_book(&mut write)?;
        let read = Db::open(db_path)?;
        let settings = AppSettings::load(&write);
        Ok(Self {
            write: Mutex::new(write),
            read: Mutex::new(read),
            prices: RwLock::new(Arc::new(book)),
            settings: RwLock::new(settings),
            report: Mutex::new(None),
            scanning: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            env,
            db_path: db_path.to_path_buf(),
            now_override: None,
            portable: false,
            helper_exe: RwLock::new(None),
            mcp_exe: RwLock::new(None),
            #[cfg(feature = "plugins")]
            plugins: Mutex::new(None),
            last_achievements: Mutex::new(0),
            last_card: Mutex::new(i64::MIN),
            git_synced_at: Mutex::new(0),
            survival_at: Mutex::new(0),
            accounts_at: Mutex::new(0),
            local: Mutex::new(Default::default()),
            local_on: Default::default(),
            phone: Default::default(),
            me: Default::default(),
            savings_cache: Mutex::new(None),
            heavy_cache: Mutex::new(HashMap::new()),
            mask_cache: Mutex::new(None),
            short_sessions: Mutex::new(HashMap::new()),
            read_only: false,
            _ro_copy: None,
        })
    }

    /// Open MyAIStats' own database read-only (MCP server): no migration, no price seeding,
    /// no network, and SQLite refuses every write (`query_only`).
    pub fn open_read_only(db_path: &Path, env: Env) -> Result<Self> {
        let (read, copy) = Db::open_read_only(db_path)?;
        let write = read.reopen_read_only()?;
        let overrides = read
            .price_overrides()?
            .into_iter()
            .map(|o| (o.model_key, o.price))
            .collect();
        let book = PriceBook::new(read.load_prices()?, overrides);
        let settings = AppSettings::load(&read);
        Ok(Self {
            write: Mutex::new(write),
            read: Mutex::new(read),
            prices: RwLock::new(Arc::new(book)),
            settings: RwLock::new(settings),
            report: Mutex::new(None),
            scanning: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            env,
            db_path: db_path.to_path_buf(),
            now_override: None,
            portable: false,
            helper_exe: RwLock::new(None),
            mcp_exe: RwLock::new(None),
            #[cfg(feature = "plugins")]
            plugins: Mutex::new(None),
            last_achievements: Mutex::new(0),
            last_card: Mutex::new(i64::MIN),
            git_synced_at: Mutex::new(0),
            survival_at: Mutex::new(0),
            accounts_at: Mutex::new(0),
            local: Mutex::new(Default::default()),
            local_on: Default::default(),
            phone: Default::default(),
            me: Default::default(),
            savings_cache: Mutex::new(None),
            heavy_cache: Mutex::new(HashMap::new()),
            mask_cache: Mutex::new(None),
            short_sessions: Mutex::new(HashMap::new()),
            read_only: true,
            _ro_copy: copy,
        })
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Folder of the database: status-line config, snapshots and backups live here too.
    pub fn data_dir(&self) -> PathBuf {
        self.db_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// Existing folders the scanner reads, for the file watcher.
    pub fn watch_roots(&self) -> Vec<PathBuf> {
        let scan = settings::load_scan_settings(&self.read.lock().unwrap());
        let mut out: Vec<PathBuf> = scanner::plan_roots(&self.env, &scan)
            .into_iter()
            .map(|r| r.path)
            .filter(|p| p.exists())
            .collect();
        #[cfg(feature = "plugins")]
        out.extend(crate::plugins::watch_folders(&self.read.lock().unwrap()));
        out.sort();
        out.dedup();
        out
    }

    /// Store limit observations from outside the scanner (network opt-ins).
    pub fn store_limits(&self, limits: &[crate::model::LimitSnapshot]) -> Result<()> {
        let mut db = self.write.lock().unwrap();
        let tx = db.transaction()?;
        Db::insert_limits(&tx, limits)?;
        crate::accounts::assign_limits(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// One poll of the Claude limits endpoint if the setting is on (the default) and the throttle
    /// allows. Never in demo or read-only mode. Without a Claude Code login nothing is sent.
    /// Returns whether new data was stored. Errors are remembered for the Limits screen and the
    /// tray, which then say that the status-line helper is used instead.
    pub fn poll_claude_limits(&self, throttle: &mut crate::net::Throttle) -> Result<bool> {
        let now = self.now();
        if self.read_only || self.now_override.is_some() {
            return Ok(false);
        }
        if !self.settings().claude_oauth_limits || !throttle.ready(now) {
            return Ok(false);
        }
        match crate::net::claude_usage(&self.env, now) {
            Ok(u) => {
                throttle.success(now);
                self.store_claude_usage(&u, now)?;
                Ok(true)
            }
            Err(e) => {
                let retry = match e {
                    crate::net::NetError::RateLimited(s) => Some(s),
                    _ => None,
                };
                throttle.failure(now, retry);
                let db = self.write.lock().unwrap();
                db.set_setting(CLAUDE_LIMITS_ERROR, &e.to_string())?;
                db.set_setting(CLAUDE_LIMITS_ERROR_KIND, net_error_kind(&e))?;
                Ok(false)
            }
        }
    }

    /// One request for the Claude Code cloud sessions if the setting is on (the default) and the
    /// throttle allows (every 10 minutes, backing off after errors). Never in demo or read-only
    /// mode; without a Claude Code login nothing is sent. Returns whether stored data changed.
    pub fn poll_cloud_sessions(&self, throttle: &mut crate::net::Throttle) -> Result<bool> {
        let now = self.now();
        if self.read_only || self.now_override.is_some() {
            return Ok(false);
        }
        if !self.settings().claude_cloud_sessions || !throttle.ready(now) {
            return Ok(false);
        }
        // Cloud sessions are Claude Code usage: not collected while Claude Code is turned off.
        let scan = settings::load_scan_settings(&self.read.lock().unwrap());
        let claude_on = scan
            .sources
            .get(crate::sources::claude_code::ID)
            .and_then(|x| x.enabled)
            .unwrap_or(true);
        if !claude_on {
            return Ok(false);
        }
        match crate::net::claude_cloud_sessions(&self.env, now) {
            Ok(raw) => {
                throttle.success_in(now, CLOUD_EVERY_MS);
                let (local, cloud): (Vec<_>, Vec<_>) =
                    raw.iter().partition(|v| crate::cloud::is_remote_control(v));
                let sessions: Vec<_> = cloud
                    .iter()
                    .filter_map(|v| crate::cloud::parse_session(v))
                    .collect();
                let local: Vec<_> = local
                    .iter()
                    .filter_map(|v| crate::cloud::session_id(v))
                    .collect();
                let forgotten = self.forget_cloud_sessions(&local)?;
                let changed = self.store_cloud_sessions(&sessions)? || forgotten;
                let db = self.write.lock().unwrap();
                db.set_setting(CLOUD_ERROR, "")?;
                db.set_setting(CLOUD_ERROR_KIND, "")?;
                db.set_setting(CLOUD_OK_AT, &now.to_string())?;
                db.set_setting(CLOUD_COUNT, &sessions.len().to_string())?;
                db.set_setting(CLOUD_LISTED, &cloud.len().to_string())?;
                Ok(changed)
            }
            Err(e) => {
                let retry = match e {
                    crate::net::NetError::RateLimited(s) => Some(s),
                    _ => None,
                };
                throttle.failure(now, retry);
                let db = self.write.lock().unwrap();
                db.set_setting(CLOUD_ERROR, &e.to_string())?;
                db.set_setting(CLOUD_ERROR_KIND, net_error_kind(&e))?;
                Ok(false)
            }
        }
    }

    /// One request for the Codex cloud task list if the user opted in and the throttle allows
    /// (every 30 minutes, backing off after errors). Returns whether new tasks were stored.
    pub fn poll_codex_tasks(&self, throttle: &mut crate::net::Throttle) -> Result<bool> {
        let now = self.now();
        if self.read_only || self.now_override.is_some() {
            return Ok(false);
        }
        if !self.settings().codex_cloud_tasks || !throttle.ready(now) {
            return Ok(false);
        }
        let result = crate::net::codex_cloud_tasks(&self.env, now);
        let db = self.write.lock().unwrap();
        match result {
            Ok(tasks) => {
                throttle.success_in(now, CODEX_TASKS_EVERY_MS);
                let new = crate::cloud::store_tasks(&db.conn, crate::cloud::CODEX_TASKS, &tasks)?;
                db.set_setting(CODEX_TASKS_ERROR, "")?;
                db.set_setting(CODEX_TASKS_ERROR_KIND, "")?;
                db.set_setting(CODEX_TASKS_OK_AT, &now.to_string())?;
                Ok(new > 0)
            }
            Err(e) => {
                let retry = match e {
                    crate::net::NetError::RateLimited(s) => Some(s),
                    _ => None,
                };
                throttle.failure(now, retry);
                db.set_setting(CODEX_TASKS_ERROR, &e.to_string())?;
                db.set_setting(CODEX_TASKS_ERROR_KIND, net_error_kind(&e))?;
                Ok(false)
            }
        }
    }

    /// Remove cloud rows of sessions that turned out to run on a person's own computer.
    pub fn forget_cloud_sessions(&self, ids: &[String]) -> Result<bool> {
        let mut db = self.write.lock().unwrap();
        let tx = db.transaction()?;
        let dirty = crate::cloud::forget(&tx, ids)?;
        if dirty.days.is_empty() {
            return Ok(false);
        }
        Db::rebuild_sessions(&tx, &dirty.sessions)?;
        Db::rebuild_rollups(&tx, &dirty.days)?;
        tx.commit()?;
        Ok(true)
    }

    /// Bring the stored cloud rows up to the sessions' current totals (see `cloud::plan`).
    pub fn store_cloud_sessions(&self, sessions: &[crate::cloud::CloudSession]) -> Result<bool> {
        let bucketer = self.bucketer();
        let prices = self.prices();
        let mut db = self.write.lock().unwrap();
        let tx = db.transaction()?;
        let stored = crate::cloud::stored(&tx)?;
        let events = crate::cloud::plan(sessions, &stored, &bucketer);
        if events.is_empty() {
            return Ok(false);
        }
        let row = RowCtx {
            bucketer: &bucketer,
            prices: &prices,
            machine: crate::cloud::MACHINE,
            file_id: None,
        };
        let dirty = Db::upsert_events(&tx, &events, &row)?;
        if !dirty.is_empty() {
            Db::rebuild_sessions(&tx, &dirty.sessions)?;
            Db::rebuild_rollups(&tx, &dirty.days)?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// What the last update check found.
    pub fn update_status(&self) -> Result<crate::update::UpdateStatus> {
        use crate::update::*;
        let db = self.read.lock().unwrap();
        let get = |k: &str| -> Result<Option<String>> {
            Ok(db.get_setting(k)?.filter(|v| !v.is_empty()))
        };
        let current = env!("CARGO_PKG_VERSION").to_string();
        let latest = get(KEY_LATEST)?;
        Ok(UpdateStatus {
            enabled: self.settings().update_check,
            newer: latest.as_deref().is_some_and(|l| is_newer(l, &current)),
            current,
            latest,
            url: get(KEY_URL)?,
            checked_at: get(KEY_CHECKED)?.and_then(|v| v.parse().ok()),
            error: get(KEY_ERROR)?,
        })
    }

    /// Ask GitHub for the newest release if the user opted in and a check is due (`force`: now).
    /// Returns a notice the first time a newer version is seen.
    pub fn poll_update(&self, force: bool) -> Result<Option<alerts::Notice>> {
        use crate::update::*;
        let s = self.settings();
        if !s.update_check || self.read_only || self.now_override.is_some() {
            return Ok(None);
        }
        let now = self.now();
        let before = self.update_status()?;
        if !force && !due(now, before.checked_at, before.error.is_some()) {
            return Ok(None);
        }
        let result = fetch_latest();
        let db = self.write.lock().unwrap();
        db.set_setting(KEY_CHECKED, &now.to_string())?;
        match result {
            Ok(r) => {
                db.set_setting(KEY_LATEST, &r.version)?;
                db.set_setting(KEY_URL, &r.url)?;
                db.set_setting(KEY_ERROR, "")?;
                let current = env!("CARGO_PKG_VERSION");
                let key = format!("update:{}", r.version);
                if is_newer(&r.version, current) && !alerts::was_sent(&db.conn, &key)? {
                    alerts::mark_sent(&db.conn, &key, now)?;
                    let lang = s.lang();
                    return Ok(Some(alerts::Notice {
                        key,
                        kind: "update".into(),
                        title: crate::i18n::t(lang, "update_title", &[("version", &r.version)]),
                        body: crate::i18n::t(lang, "update_body", &[("current", current)]),
                    }));
                }
            }
            Err(e) => db.set_setting(KEY_ERROR, &e.to_string())?,
        }
        Ok(None)
    }

    /// Store one answer of the usage endpoint: windows, extra usage and saved resets.
    pub fn store_claude_usage(&self, u: &crate::net::ClaudeUsage, now: i64) -> Result<()> {
        let mut db = self.write.lock().unwrap();
        let tx = db.transaction()?;
        Db::insert_limits(&tx, &u.windows)?;
        crate::accounts::assign_limits(&tx)?;
        if let Some(e) = &u.extra {
            resets::store_extra(&tx, crate::sources::claude_code::ID, now, e)?;
        }
        if let Some(b) = &u.banked {
            resets::store_banked(&tx, crate::sources::claude_code::ID, now, b)?;
        }
        tx.commit()?;
        db.set_setting(CLAUDE_LIMITS_ERROR, "")?;
        db.set_setting(CLAUDE_LIMITS_ERROR_KIND, "")?;
        db.set_setting(CLAUDE_LIMITS_OK_AT, &now.to_string())?;
        Ok(())
    }

    pub fn set_helper_exe(&self, path: PathBuf) {
        *self.helper_exe.write().unwrap() = Some(path);
    }

    pub fn set_mcp_exe(&self, path: PathBuf) {
        *self.mcp_exe.write().unwrap() = Some(path);
    }

    /// The MCP server binary, or its bare name when this build has none (dev, demo).
    fn mcp_exe(&self) -> (PathBuf, bool) {
        match self.mcp_exe.read().unwrap().clone() {
            Some(p) => (p, true),
            None => (
                PathBuf::from(format!(
                    "{}{}",
                    crate::mcp::install::MCP_BIN,
                    std::env::consts::EXE_SUFFIX
                )),
                false,
            ),
        }
    }

    /// One of the Claude Code config files we offer to edit.
    fn mcp_target(&self, path: &Option<String>) -> Result<PathBuf> {
        let targets = crate::mcp::install::targets(&self.env);
        match path {
            Some(p) => targets
                .into_iter()
                .find(|t| t.to_string_lossy() == p.as_str())
                .ok_or_else(|| anyhow!("not a Claude Code config file: {p}")),
            None => targets
                .into_iter()
                .next()
                .ok_or_else(|| anyhow!("no Claude Code config file")),
        }
    }

    fn day_fraction(&self) -> f64 {
        let start = self.bucketer().day_start_ms(self.calendar().today);
        ((self.now() - start) as f64 / 86_400_000.0).clamp(0.0, 1.0)
    }

    /// Background work, every few seconds to a minute: read status-line snapshots, update the
    /// context flags the status-line helper reads, and work out notifications and tray lines.
    pub fn tick(&self) -> Result<TickOutput> {
        if self.read_only {
            return Ok(TickOutput::default());
        }
        let data_changed = self.local_sync()?;
        self.phone_sync();
        let now = self.now();
        let s = self.settings();
        let data = self.data_dir();
        let prices = self.prices();
        let bucketer = self.bucketer();
        let mut db = self.write.lock().unwrap();
        let limits_changed = statusline::ingest(&mut db, &data)? > 0;
        // Resets found in the snapshot history (scheduled, early, saved).
        resets::detect(&db.conn)?;
        let ach_due = {
            let mut last = self.last_achievements.lock().unwrap();
            let due = now - *last >= 60_000;
            if due {
                *last = now;
            }
            due
        };
        if ach_due {
            let tx = db.transaction()?;
            achievements::sync(&tx, &s, &bucketer)?;
            tx.commit()?;
            // Weekly reports that are due (also the ones missed while the app was closed).
            // Not during a scan: the numbers would be incomplete.
            if !self.is_scanning() {
                report::catch_up(&db.conn, &s, &prices, &bucketer, now)?;
                // README card: regenerated once a day when turned on.
                let today = bucketer.today(now);
                let path = s.card_path.trim();
                let mut last = self.last_card.lock().unwrap();
                if s.card_auto && !path.is_empty() && *last != today {
                    *last = today;
                    let d = card::data(&db.conn, &s, today)?;
                    let svg = card::render(&d, &card::CardOptions::from_settings(&s, s.lang()));
                    if let Err(e) = card::save(&svg, Path::new(path)) {
                        tracing::warn!("README card: {e:#}");
                    }
                }
            }
        }
        let c = alerts::Ctx {
            settings: &s,
            prices: &prices,
            bucketer: &bucketer,
            now,
        };
        let flags = alerts::recent_context_flags(&db.conn, &c)?;
        let flags_path = statusline::flags_path(&data);
        if flags_path.parent().is_some_and(Path::exists) {
            let text = serde_json::to_vec(&context::flags_json(&flags))?;
            if std::fs::read(&flags_path).ok().as_deref() != Some(text.as_slice()) {
                statusline::write_atomic(&flags_path, &text)?;
            }
        }
        let mut notices = alerts::evaluate(&db.conn, &c, &flags)?;
        if !notices.is_empty() {
            alerts::prune(&db.conn, now)?;
        }
        let mut tray = alerts::tray(&db.conn, &c)?;
        drop(db);
        if s.incognito {
            let m = self.mask()?;
            for n in notices.iter_mut() {
                n.title = m.text(&n.title);
                n.body = m.text(&n.body);
            }
            tray.today = m.text(&tray.today);
            for l in tray.limits.iter_mut() {
                *l = m.text(l);
            }
        }
        Ok(TickOutput {
            notices,
            tray,
            limits_changed,
            data_changed,
        })
    }

    /// Let the local model proxies run (the desktop app; never tools, tests or the demo).
    pub fn enable_local_proxies(&self) {
        self.local_on
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = self.local_sync();
    }

    /// Let the phone view server run when it is turned on (the desktop app only).
    pub fn enable_phone_view(self: &std::sync::Arc<Self>) {
        let _ = self.me.set(std::sync::Arc::downgrade(self));
        self.phone_sync();
    }

    /// Start or stop the phone view server to match the settings.
    pub fn phone_sync(&self) {
        let s = self.settings();
        let me = self.me.get().cloned();
        let want = (s.phone_view && me.is_some() && !self.read_only && self.now_override.is_none())
            .then_some(s.phone_port);
        self.phone
            .lock()
            .unwrap()
            .sync(want, me.unwrap_or_default());
    }

    /// Address phones open: the computer's local network address (a fixed example in the demo).
    fn phone_base(&self, port: u16) -> Option<String> {
        if self.now_override.is_some() {
            return Some(format!("http://192.168.1.20:{port}"));
        }
        crate::phone::base_url(port)
    }

    fn phone_status(&self) -> crate::phone::PhoneStatus {
        let s = self.settings();
        let st = self.phone.lock().unwrap();
        let port = st.server.as_ref().map_or(s.phone_port, |x| x.port);
        let devices = st.pairing.lock().unwrap().devices(self.now());
        crate::phone::PhoneStatus {
            enabled: s.phone_view,
            running: st.server.is_some(),
            error: st.error.as_ref().map(|(_, e)| e.clone()),
            port,
            address: s.phone_view.then(|| self.phone_base(port)).flatten(),
            devices,
            link_minutes: s.phone_link_minutes,
        }
    }

    /// Summary for the phone page (masked by `call` like every other answer).
    fn phone_summary(&self) -> Result<Value> {
        let s = self.settings();
        let today = self.calendar().today;
        let last30 = json!({ "fromDay": today - 29, "toDay": today });
        let ov = self.call("overview", json!({ "filters": {} }))?;
        let period = |k: &str| json!({ "tokens": ov[k]["tokens"], "cost": ov[k]["cost"], "prevCost": ov[k]["prevCost"] });
        let limits: Vec<Value> = self
            .call("limits", json!({}))?
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|l| {
                let tool = l["tool"].as_str().unwrap_or_default().to_string();
                json!({
                    "tool": tool,
                    "toolName": crate::i18n::tool_name(&tool),
                    "window": l["window"],
                    "usedPercent": l["usedPercent"],
                    "resetsAt": l["resetsAt"],
                    "account": l["account"],
                })
            })
            .collect();
        let top = |dim: &str, n: usize, name: &dyn Fn(&str) -> String| -> Result<Vec<Value>> {
            let v = self.call("breakdown", json!({ "filters": last30, "dimension": dim }))?;
            let mut rows = v.as_array().cloned().unwrap_or_default();
            rows.sort_by(|a, b| {
                let c = |r: &Value| r["cost"].as_f64().unwrap_or(0.0);
                c(b).total_cmp(&c(a))
            });
            Ok(rows
                .into_iter()
                .take(n)
                .map(|r| {
                    let key = r["key"].as_str().unwrap_or_default().to_string();
                    json!({ "key": key, "name": name(&key), "cost": r["cost"], "tokens": r["tokens"]["total"] })
                })
                .collect())
        };
        let same = |k: &str| k.to_string();
        let tools = top("source", 8, &|k| crate::i18n::tool_name(k))?;
        let models = top("model", 5, &same)?;
        let projects = top("project", 5, &same)?;
        let sessions: Vec<Value> = self.call(
            "sessions",
            json!({ "filters": {}, "query": { "limit": 6 } }),
        )?["rows"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|r| {
                let tool = r["source"].as_str().unwrap_or_default().to_string();
                json!({
                    "toolName": crate::i18n::tool_name(&tool),
                    "project": r["project"],
                    "model": r["model"],
                    "startTs": r["startTs"],
                    "activeMs": r["activeMs"],
                    "cost": r["cost"],
                    "tokens": r["tokens"]["total"],
                })
            })
            .collect();
        Ok(json!({
            "lang": s.lang(),
            "currency": s.currency,
            "rate": s.currency_rate,
            "incognito": s.incognito,
            "generatedAt": self.now(),
            "today": period("today"),
            "week": period("week"),
            "month": period("month"),
            "last30": ov["last30"],
            "limits": limits,
            "tools": tools,
            "models": models,
            "projects": projects,
            "sessions": sessions,
        }))
    }

    /// Start and stop the local model proxies to match the settings, and store what they
    /// recorded. Returns whether anything was stored.
    pub fn local_sync(&self) -> Result<bool> {
        let on = self.local_on.load(std::sync::atomic::Ordering::Relaxed)
            && !self.read_only
            && self.now_override.is_none();
        let wanted = if on {
            crate::local::endpoints(&self.settings())
        } else {
            Vec::new()
        };
        let records = {
            let mut r = self.local.lock().unwrap();
            r.sync(&wanted);
            r.sink.take()
        };
        self.store_local(records)
    }

    /// Store requests recorded by the local model proxies.
    pub fn store_local(&self, mut records: Vec<crate::local::Record>) -> Result<bool> {
        if records.is_empty() {
            return Ok(false);
        }
        let bucketer = self.bucketer();
        let prices = self.prices();
        let sink = self.local.lock().unwrap().sink.clone();
        let mut db = self.write.lock().unwrap();
        let tx = db.transaction()?;
        let (events, timings) = crate::local::events(&tx, &mut records, &sink)?;
        let row = RowCtx {
            bucketer: &bucketer,
            prices: &prices,
            machine: "",
            file_id: None,
        };
        let dirty = Db::upsert_events(&tx, &events, &row)?;
        crate::local::store_timings(&tx, &timings)?;
        if !dirty.is_empty() {
            Db::rebuild_sessions(&tx, &dirty.sessions)?;
            Db::rebuild_rollups(&tx, &dirty.days)?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Settings files the status-line helper may be installed into, checked against `path`.
    fn helper_target(
        &self,
        tool: &Option<String>,
        path: &Option<String>,
    ) -> Result<(HelperTool, PathBuf)> {
        let tool = tool
            .as_deref()
            .and_then(HelperTool::parse)
            .ok_or_else(|| anyhow!("missing or unknown tool"))?;
        let targets = statusline::targets(&self.env, tool);
        let path = match path.as_deref().filter(|p| !p.is_empty()) {
            Some(p) => targets
                .into_iter()
                .find(|t| t == Path::new(p))
                .ok_or_else(|| anyhow!("not a known settings file: {p}"))?,
            None => targets
                .into_iter()
                .next()
                .ok_or_else(|| anyhow!("no settings file for {}", tool.arg()))?,
        };
        Ok((tool, path))
    }

    fn helper_command(&self, tool: HelperTool) -> Result<String> {
        let exe = self
            .helper_exe
            .read()
            .unwrap()
            .clone()
            .ok_or_else(|| anyhow!("the status-line helper is not available in this build"))?;
        Ok(statusline::helper_command(&exe, tool, &self.data_dir()))
    }

    pub fn now(&self) -> i64 {
        self.now_override.unwrap_or_else(now_ms)
    }

    pub fn settings(&self) -> AppSettings {
        self.settings.read().unwrap().clone()
    }

    pub fn bucketer(&self) -> Bucketer {
        Bucketer::from_name(&self.settings().tz_name())
    }

    pub fn calendar(&self) -> Calendar {
        Calendar {
            today: self.bucketer().today(self.now()),
            week_starts_monday: self.settings().week_starts_monday,
        }
    }

    pub fn prices(&self) -> Arc<PriceBook> {
        self.prices.read().unwrap().clone()
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::SeqCst)
    }

    pub fn cancel_scan(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn last_report(&self) -> Option<ScanReport> {
        self.report.lock().unwrap().clone()
    }

    /// Full scan of every enabled source. Only one runs at a time.
    pub fn scan(&self, progress: &(dyn Fn(Progress) + Sync)) -> Result<ScanReport> {
        if self.scanning.swap(true, Ordering::SeqCst) {
            bail!("a scan is already running");
        }
        self.cancel.store(false, Ordering::SeqCst);
        let result = self.run_scan(None, &self.cancel, progress);
        self.scanning.store(false, Ordering::SeqCst);
        let report = result?;
        *self.report.lock().unwrap() = Some(report.clone());
        let _ = self.accounts_sync(true);
        // Commits are linked at most every 10 minutes; a failure never fails the scan.
        let _ = self.git_sync(false);
        let _ = self.survival_sync(false);
        Ok(report)
    }

    /// Link sessions to git commits (F1). Runs git outside the database lock. Without `force`
    /// it is skipped when the last sync was less than 10 minutes ago.
    pub fn git_sync(&self, force: bool) -> Result<git::SyncReport> {
        let s = self.settings();
        // Demo and benchmark databases hold synthetic commits for folders that don't exist.
        if !s.git_link || self.now_override.is_some() {
            return Ok(git::SyncReport::default());
        }
        let now = self.now();
        {
            let mut last = self.git_synced_at.lock().unwrap();
            if !force && now - *last < 10 * 60_000 && now >= *last {
                return Ok(git::SyncReport::default());
            }
            *last = now;
        }
        let plan = self.with_read(|db| git::plan(&db.conn))?;
        let scans = git::collect(&plan, s.git_hide_subjects, force);
        self.with_tx(|tx| git::store(tx, &scans, now))
    }

    /// Measure code survival of linked commits (9) for up to 15 seconds, at most every 10
    /// minutes unless forced. Runs git outside the database lock.
    pub fn survival_sync(&self, force: bool) -> Result<usize> {
        let s = self.settings();
        if !s.git_link || self.now_override.is_some() {
            return Ok(0);
        }
        let now = self.now();
        {
            let mut last = self.survival_at.lock().unwrap();
            if !force && now - *last < 10 * 60_000 && now >= *last {
                return Ok(0);
            }
            *last = now;
        }
        let jobs = self.with_read(|db| crate::survival::pending(&db.conn, now, 400))?;
        if jobs.is_empty() {
            return Ok(0);
        }
        let done = crate::survival::measure(&jobs, std::time::Duration::from_secs(15));
        self.with_tx(|tx| crate::survival::store(tx, &done))?;
        Ok(done.len())
    }

    /// Re-scan specific files (file watcher). Returns `None` while a full scan runs.
    pub fn scan_paths(&self, paths: &[PathBuf]) -> Result<Option<ScanReport>> {
        if self.scanning.swap(true, Ordering::SeqCst) {
            return Ok(None);
        }
        let never = AtomicBool::new(false);
        let result = self.run_scan(Some(paths), &never, &|_| {});
        self.scanning.store(false, Ordering::SeqCst);
        if result.is_ok() {
            let _ = self.accounts_sync(false);
        }
        result.map(Some)
    }

    /// Read the tools' logins and give new sessions and limit observations their account (16).
    /// Without `force` at most once a minute. Never in demo, benchmark or read-only mode.
    pub fn accounts_sync(&self, force: bool) -> Result<bool> {
        if self.read_only || self.now_override.is_some() {
            return Ok(false);
        }
        let now = self.now();
        {
            let mut last = self.accounts_at.lock().unwrap();
            if !force && now - *last < 60_000 && now >= *last {
                return Ok(false);
            }
            *last = now;
        }
        let logins = crate::accounts::detect(&self.env);
        self.with_tx(|tx| crate::accounts::sync(tx, &logins, now))
    }

    fn run_scan(
        &self,
        paths: Option<&[PathBuf]>,
        cancel: &AtomicBool,
        progress: &(dyn Fn(Progress) + Sync),
    ) -> Result<ScanReport> {
        let mut db = self.write.lock().unwrap();
        let roots = scanner::plan_roots(&self.env, &settings::load_scan_settings(&db));
        let bucketer = self.bucketer();
        let prices = self.prices();
        let ctx = ScanCtx {
            bucketer: &bucketer,
            prices: &prices,
            cancel,
            progress,
        };
        #[allow(unused_mut)]
        let mut report = match paths {
            Some(p) => scanner::scan_paths(&mut db, &roots, p, &ctx)?,
            None => scanner::scan(&mut db, &roots, &ctx)?,
        };
        #[cfg(feature = "plugins")]
        if !self.read_only && !report.cancelled {
            let mut reg = self.plugins.lock().unwrap();
            if crate::plugins::discover(&self.data_dir()).is_empty() {
                // Nothing to run: do not start the engine.
            } else {
                if reg.is_none() {
                    *reg = Some(crate::plugins::Registry::new()?);
                }
                let diags = crate::plugins::scan(
                    &mut db,
                    reg.as_mut().unwrap(),
                    &self.data_dir(),
                    &ctx,
                    paths,
                    self.now(),
                )?;
                for d in &diags {
                    report.files_seen += d.files_seen;
                    report.files_parsed += d.files_parsed;
                    report.events_inserted += d.events;
                }
                report.sources.extend(diags);
            }
        }
        Ok(report)
    }

    /// Run `f` with the plugin registry (created on first use).
    #[cfg(feature = "plugins")]
    fn with_plugins<T>(
        &self,
        f: impl FnOnce(&mut crate::plugins::Registry) -> Result<T>,
    ) -> Result<T> {
        if self.read_only {
            bail!("plugins are not available in read-only mode");
        }
        let mut reg = self.plugins.lock().unwrap();
        if reg.is_none() {
            *reg = Some(crate::plugins::Registry::new()?);
        }
        f(reg.as_mut().unwrap())
    }

    /// Download prices when due (or forced) and re-price stored events if the catalog changed.
    pub fn refresh_prices(&self, force: bool) -> Result<fetch::RefreshOutcome> {
        let out = {
            let mut db = self.write.lock().unwrap();
            fetch::refresh_if_stale(&mut db, self.now(), force, fetch::download)?
        };
        if out.status == fetch::RefreshStatus::Downloaded {
            self.reload_prices(true)?;
        }
        Ok(out)
    }

    fn reload_prices(&self, reprice: bool) -> Result<()> {
        let mut db = self.write.lock().unwrap();
        let book = Arc::new(fetch::load_book(&mut db)?);
        if reprice {
            db.reprice_all(&book)?;
        }
        *self.prices.write().unwrap() = book;
        Ok(())
    }

    /// Backups in the app data folder, newest first.
    pub fn backup_list(&self) -> Vec<Value> {
        let dir = data::backups_dir(&self.data_dir());
        let mut out: Vec<(i64, Value)> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "db"))
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                let mtime = m
                    .modified()
                    .ok()?
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()?
                    .as_millis() as i64;
                Some((
                    mtime,
                    json!({ "path": e.path().to_string_lossy(), "name": e.file_name().to_string_lossy(), "bytes": m.len(), "modified": mtime }),
                ))
            })
            .collect();
        out.sort_by_key(|x| std::cmp::Reverse(x.0));
        out.into_iter().map(|x| x.1).collect()
    }

    /// Reload what is cached from the database after it was replaced or emptied.
    fn reload_after_replace(&self, db: &mut Db) -> Result<()> {
        *self.settings.write().unwrap() = AppSettings::load(db);
        *self.prices.write().unwrap() = Arc::new(fetch::load_book(db)?);
        *self.savings_cache.lock().unwrap() = None;
        self.heavy_cache.lock().unwrap().clear();
        *self.last_achievements.lock().unwrap() = 0;
        *self.git_synced_at.lock().unwrap() = 0;
        *self.survival_at.lock().unwrap() = 0;
        Ok(())
    }

    /// Replace the database with a backup. The current database is backed up first.
    pub fn restore_from(&self, src: &Path) -> Result<()> {
        if self.is_scanning() {
            bail!("wait for the scan to finish");
        }
        data::validate_backup(src)?;
        let safety = data::backups_dir(&self.data_dir())
            .join(format!("before-restore-{}", data::backup_name(self.now())));
        let _read = self.read.lock().unwrap();
        let mut db = self.write.lock().unwrap();
        data::backup(&db.conn, &safety)?;
        data::restore(&mut db.conn, src)?;
        self.reload_after_replace(&mut db)
    }

    /// "Delete all MyAIStats data": restore any status line we installed, empty the database
    /// and remove MyAIStats' own folders in its data directory. Other tools' files are not
    /// touched (except the status-line restore, which puts their settings back as they were).
    pub fn wipe_all(&self) -> Result<()> {
        if self.is_scanning() {
            bail!("wait for the scan to finish");
        }
        let dir = self.data_dir();
        for h in statusline::status(&self.env, &dir) {
            if h.installed {
                statusline::uninstall(&dir, h.tool, Path::new(&h.path))?;
            }
        }
        let _read = self.read.lock().unwrap();
        let mut db = self.write.lock().unwrap();
        data::wipe_database(&db.conn)?;
        for d in data::OWN_DIRS {
            let p = dir.join(d);
            if p.is_dir() {
                std::fs::remove_dir_all(&p).with_context(|| format!("remove {}", p.display()))?;
            }
        }
        self.reload_after_replace(&mut db)
    }

    pub(crate) fn with_read<T>(&self, f: impl FnOnce(&Db) -> Result<T>) -> Result<T> {
        let db = self.read.lock().unwrap();
        f(&db)
    }

    /// `with_read` for a slow command, cached until the database changes (`PRAGMA
    /// data_version`; settings and prices live in the database too) or the day changes.
    fn cached_read(
        &self,
        cmd: &str,
        f: &Filters,
        mode: CostMode,
        run: impl FnOnce(&Db) -> Result<Value>,
    ) -> Result<Value> {
        const HEAVY_CACHE_MAX: usize = 48;
        let key = format!(
            "{cmd}|{}|{mode:?}|{}",
            serde_json::to_string(f)?,
            self.calendar().today
        );
        self.with_read(|db| {
            let version: i64 = db.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?;
            if let Some((v, out)) = self.heavy_cache.lock().unwrap().get(&key) {
                if *v == version {
                    return Ok(out.clone());
                }
            }
            let out = run(db)?;
            let mut cache = self.heavy_cache.lock().unwrap();
            if cache.len() >= HEAVY_CACHE_MAX {
                cache.clear();
            }
            cache.insert(key, (version, out.clone()));
            Ok(out)
        })
    }

    /// Run `f` in one write transaction.
    fn with_tx<T>(&self, f: impl FnOnce(&rusqlite::Transaction) -> Result<T>) -> Result<T> {
        let mut db = self.write.lock().unwrap();
        let tx = db.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn app_info(&self, demo: bool) -> Result<AppInfo> {
        let s = self.settings();
        let (events, fetched_at, err) = self.with_read(|db| {
            Ok((
                db.event_count()?,
                db.get_setting(fetch::SETTING_FETCHED_AT)?
                    .and_then(|v| v.parse().ok()),
                db.get_setting(fetch::SETTING_LAST_ERROR)?
                    .filter(|e| !e.is_empty()),
            ))
        })?;
        Ok(AppInfo {
            version: env!("CARGO_PKG_VERSION").into(),
            db_path: self.db_path.to_string_lossy().into(),
            events,
            timezone: s.tz_name(),
            today: self.calendar().today,
            now: self.now(),
            scanning: self.is_scanning(),
            demo,
            portable: self.portable,
            price_models: self.prices().len(),
            prices_fetched_at: fetched_at,
            prices_error: err,
        })
    }

    /// Run one UI command. Long-running ones (`scan`) block; the Tauri shell runs them on a
    /// worker thread and reports progress through events.
    pub fn call(&self, cmd: &str, args: Value) -> Result<Value> {
        if !self.settings().incognito || UNMASKED.contains(&cmd) {
            return self.call_inner(cmd, args, None);
        }
        let mask = self.mask()?;
        let mut out = self.call_inner(cmd, args, Some(&mask))?;
        mask.apply(&mut out, &mut self.short_sessions.lock().unwrap());
        Ok(out)
    }

    /// Incognito alias tables for the current data.
    pub fn mask(&self) -> Result<Arc<Mask>> {
        self.with_read(|db| {
            let key: String = db.conn.query_row(
                "SELECT (SELECT count(*) || ':' || coalesce(max(end_ts), 0) FROM session) || ':' ||
                        (SELECT count(*) FROM git_repo)",
                [],
                |r| r.get(0),
            )?;
            let mut cache = self.mask_cache.lock().unwrap();
            if let Some((k, m)) = cache.as_ref() {
                if *k == key {
                    return Ok(m.clone());
                }
            }
            let home = self.env.home.to_string_lossy().into_owned();
            let m = Arc::new(Mask::build(&db.conn, Some(&home))?);
            *cache = Some((key, m.clone()));
            Ok(m)
        })
    }

    fn call_inner(&self, cmd: &str, args: Value, mask: Option<&Mask>) -> Result<Value> {
        let mut a: Args = if args.is_null() {
            Args::default()
        } else {
            serde_json::from_value(args).context("bad arguments")?
        };
        if let Some(m) = mask {
            m.unmask_filters(&mut a.filters);
            let short = self.short_sessions.lock().unwrap();
            let full = |id: &mut String| {
                if let Some(f) = short.get(id.as_str()) {
                    *id = f.clone();
                }
            };
            if let Some(id) = a.session_id.as_mut() {
                full(id);
            }
            for k in a.keys.iter_mut().flatten() {
                full(&mut k.session_id);
            }
        }
        if query::by_session(&a.filters) {
            let f = a.filters.clone();
            a.filters.tag_table =
                Some(self.with_read(|db| query::prepare_tag_rollup(&db.conn, &f))?);
        }
        let s = self.settings();
        let mode = a.mode.unwrap_or(s.cost_mode);
        let cal = self.calendar();
        let f = &a.filters;
        let need = |o: Option<String>, what: &str| {
            o.filter(|v| !v.is_empty())
                .ok_or_else(|| anyhow!("missing {what}"))
        };
        match cmd {
            // ---------------------------------------------------------------- dashboards
            "facets" => self.with_read(|db| to_value(query::facets(&db.conn)?)),
            "totals" => self.with_read(|db| to_value(query::totals(&db.conn, f, mode)?)),
            "overview" => self.with_read(|db| to_value(query::overview(&db.conn, f, mode, cal)?)),
            "token_series" => self.with_read(|db| {
                to_value(query::token_series(
                    &db.conn,
                    f,
                    mode,
                    a.granularity.unwrap_or(Granularity::Day),
                    cal,
                )?)
            }),
            "split_series" => self.with_read(|db| {
                to_value(query::split_series(
                    &db.conn,
                    f,
                    mode,
                    a.granularity.unwrap_or(Granularity::Day),
                    a.dimension.unwrap_or(Dimension::Source),
                    a.metric.unwrap_or(Metric::Tokens),
                    a.top.unwrap_or(8),
                    cal,
                )?)
            }),
            "breakdown" => self.with_read(|db| {
                to_value(query::breakdown(
                    &db.conn,
                    f,
                    mode,
                    a.dimension.unwrap_or(Dimension::Source),
                )?)
            }),
            "preferences" => self.with_read(|db| {
                to_value(query::preferences(
                    &db.conn,
                    f,
                    mode,
                    a.dimension.unwrap_or(Dimension::Source),
                    a.metric.unwrap_or(Metric::Tokens),
                    cal,
                )?)
            }),
            "what_if" => {
                let target = need(a.target, "target")?;
                let source = a.from_model.filter(|s| !s.trim().is_empty());
                let prices = self.prices();
                self.with_read(|db| {
                    to_value(query::what_if(
                        &db.conn,
                        f,
                        &prices,
                        &target,
                        source.as_deref(),
                    )?)
                })
            }
            "what_if_models" => to_value(self.prices().catalog_models()),
            "unpriced" => self.with_read(|db| to_value(query::unpriced(&db.conn)?)),
            "time_patterns" => {
                self.with_read(|db| to_value(query::time_patterns(&db.conn, f, mode, a.year, cal)?))
            }
            "projects" => self.cached_read(cmd, f, mode, |db| {
                to_value(query::projects(&db.conn, f, mode, cal)?)
            }),
            "sessions" => {
                let q = a.query.unwrap_or_default();
                self.with_read(|db| to_value(query::sessions(&db.conn, f, mode, &q)?))
            }
            "session_detail" => {
                let (src, id) = (need(a.source, "source")?, need(a.session_id, "sessionId")?);
                self.with_read(|db| to_value(query::session_detail(&db.conn, &src, &id, mode)?))
            }
            // A full pass over the requests; cached until the database changes (settings and
            // price overrides live in the database too).
            "savings" => self.with_read(|db| {
                let key = format!("{}|{}", serde_json::to_string(f)?, cal.today);
                let version: i64 = db.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?;
                let mut cache = self.savings_cache.lock().unwrap();
                if let Some((k, v, out)) = cache.as_ref() {
                    if *k == key && *v == version {
                        return Ok(out.clone());
                    }
                }
                let out = to_value(savings::savings(
                    &db.conn,
                    f,
                    &self.prices(),
                    &s,
                    cal.today,
                )?)?;
                *cache = Some((key, version, out.clone()));
                Ok(out)
            }),
            "compare" => self.with_read(|db| {
                to_value(compare::compare(
                    &db.conn,
                    f,
                    mode,
                    a.compare_mode.unwrap_or(compare::CompareMode::Previous),
                    a.compare_range,
                    cal,
                )?)
            }),
            // ---------------------------------------------------------------- code (git)
            "code_stats" => self.with_read(|db| to_value(git::code_stats(&db.conn, f, mode)?)),
            // ------------------------------------------------------------- agents and models
            "agent_actions" => {
                let b = self.bucketer();
                self.cached_read(cmd, f, mode, |db| {
                    to_value(crate::agents::by_action(&db.conn, f, mode, &b)?)
                })
            }
            "agent_loops" => {
                let b = self.bucketer();
                self.cached_read(cmd, f, mode, |db| {
                    to_value(crate::agents::loops(&db.conn, f, mode, &b, 50)?)
                })
            }
            "heavy_files" => {
                let (b, prices) = (self.bucketer(), self.prices());
                self.cached_read(cmd, f, mode, |db| {
                    to_value(crate::agents::heavy_files(&db.conn, f, &b, &prices, 50)?)
                })
            }
            "api_errors" => {
                let b = self.bucketer();
                self.with_read(|db| to_value(crate::agents::errors(&db.conn, f, &b)?))
            }
            "efficiency" => {
                let (b, prices, now) = (self.bucketer(), self.prices(), self.now());
                self.cached_read(cmd, f, mode, |db| {
                    to_value(crate::efficiency::report(
                        &db.conn, f, mode, &prices, &b, now,
                    )?)
                })
            }
            "session_tree" => {
                let (src, id) = (need(a.source, "source")?, need(a.session_id, "sessionId")?);
                self.with_read(|db| {
                    let mut tree = crate::efficiency::session_tree(&db.conn, &src, &id, mode)?;
                    tree.health = crate::efficiency::session_health(&db.conn, &src, &id, mode)?;
                    to_value(tree)
                })
            }
            "model_speed" => self.cached_read(cmd, f, mode, |db| {
                to_value(crate::agents::speed(&db.conn, f)?)
            }),
            "speed_days" => {
                let b = self.bucketer();
                self.cached_read(cmd, f, mode, |db| {
                    to_value(crate::timing::speed_days(&db.conn, f, &b)?)
                })
            }
            "waiting" => {
                let b = self.bucketer();
                self.cached_read(cmd, f, mode, |db| {
                    to_value(crate::timing::waiting(&db.conn, f, &b)?)
                })
            }
            "best_start" => {
                let (b, now) = (self.bucketer(), self.now());
                self.cached_read(cmd, f, mode, |db| {
                    to_value(crate::timing::best_start(&db.conn, f, &b, now)?)
                })
            }
            "line_cost" => self.cached_read(cmd, f, mode, |db| {
                to_value(crate::agents::line_cost(&db.conn, f, mode)?)
            }),
            "session_what_if" => {
                let (src, id) = (need(a.source, "source")?, need(a.session_id, "sessionId")?);
                let prices = self.prices();
                self.with_read(|db| {
                    to_value(crate::agents::session_what_if(
                        &db.conn, &src, &id, &prices,
                    )?)
                })
            }
            "active_hours" => self.cached_read(cmd, f, mode, |db| {
                to_value(query::active_hours(&db.conn, f)?)
            }),
            "search" => {
                let text = a.text.unwrap_or_default();
                self.with_read(|db| to_value(crate::search::search(&db.conn, &text, mode, 8)?))
            }
            "update_status" => to_value(self.update_status()?),
            "update_open" => {
                let url = self.update_status()?.url;
                crate::update::open_release_page(
                    url.as_deref().unwrap_or(crate::update::RELEASES_PAGE),
                )?;
                Ok(Value::Null)
            }
            "update_check_now" => {
                if !self.settings().update_check {
                    bail!("turn on the update check first");
                }
                self.poll_update(true)?;
                to_value(self.update_status()?)
            }
            "plan_advice" => {
                let now = self.now();
                self.with_read(|db| to_value(crate::plans::advice(&db.conn, now)?))
            }
            "session_commits" => {
                let (src, id) = (need(a.source, "source")?, need(a.session_id, "sessionId")?);
                self.with_read(|db| to_value(git::session_commits(&db.conn, &src, &id, mode)?))
            }
            "git_sync" => {
                let r = self.git_sync(true)?;
                let _ = self.survival_sync(true);
                to_value(r)
            }
            // ---------------------------------------------------------------- tags & notes
            "tags" => self.with_read(|db| to_value(tags::tags(&db.conn)?)),
            "tag_save" => {
                let t = a.tag.ok_or_else(|| anyhow!("missing tag"))?;
                to_value(tags::save_tag(&self.write.lock().unwrap().conn, &t)?)
            }
            "tag_delete" => {
                let id = a.id.ok_or_else(|| anyhow!("missing id"))?;
                self.with_tx(|tx| tags::delete_tag(tx, id).map(|_| ()))?;
                Ok(Value::Null)
            }
            "tag_sessions" => {
                let keys = a.keys.unwrap_or_default();
                let (add, remove) = (a.add.unwrap_or_default(), a.remove.unwrap_or_default());
                self.with_tx(|tx| tags::tag_sessions(tx, &keys, &add, &remove))?;
                Ok(Value::Null)
            }
            "session_tags" => {
                let (src, id) = (need(a.source, "source")?, need(a.session_id, "sessionId")?);
                self.with_read(|db| {
                    Ok(json!({
                        "tags": tags::session_tags(&db.conn, &src, &id)?,
                        "note": tags::note(&db.conn, &src, &id)?,
                    }))
                })
            }
            "note_set" => {
                if mask.is_some() {
                    bail!("turn off incognito to edit notes");
                }
                let (src, id) = (need(a.source, "source")?, need(a.session_id, "sessionId")?);
                let text = a.note.unwrap_or_default();
                let now = self.now();
                self.with_tx(|tx| tags::set_note(tx, &src, &id, &text, now))?;
                Ok(Value::Null)
            }
            "tag_rules" => self.with_read(|db| to_value(tags::rules(&db.conn)?)),
            "tag_rule_save" => {
                if mask.is_some() {
                    bail!("turn off incognito to edit rules");
                }
                let r = a.rule.ok_or_else(|| anyhow!("missing rule"))?;
                to_value(self.with_tx(|tx| tags::save_rule(tx, &r))?)
            }
            "tag_rule_delete" => {
                let id = a.id.ok_or_else(|| anyhow!("missing id"))?;
                self.with_tx(|tx| tags::delete_rule(tx, id))?;
                Ok(Value::Null)
            }
            "work_kinds" => self.cached_read(cmd, f, mode, |db| {
                to_value(crate::code::work_kinds(
                    &db.conn,
                    f,
                    mode,
                    a.granularity.unwrap_or(Granularity::Month),
                    cal,
                )?)
            }),
            "session_work" => {
                let (src, id) = (need(a.source, "source")?, need(a.session_id, "sessionId")?);
                self.with_read(|db| to_value(crate::code::session_work(&db.conn, &src, &id)?))
            }
            "session_work_set" => {
                let (src, id) = (need(a.source, "source")?, need(a.session_id, "sessionId")?);
                let kind = a.kind.filter(|k| !k.is_empty());
                self.with_tx(|tx| crate::code::set_session_work(tx, &src, &id, kind.as_deref()))?;
                Ok(Value::Null)
            }
            "accounts" => {
                let hide = self.settings().incognito;
                self.with_read(|db| {
                    let mut list = crate::accounts::list(&db.conn, mode)?;
                    if hide {
                        // Only the folder's own name: a config folder outside the home folder
                        // would show where the user keeps things.
                        for a in &mut list {
                            for f in &mut a.folders {
                                let name = f.trim_end_matches(['/', '\\']);
                                *f = name.rsplit(['/', '\\']).next().unwrap_or(name).to_string();
                            }
                        }
                    }
                    to_value(list)
                })
            }
            "account_rename" => {
                let id = a.id.ok_or_else(|| anyhow!("missing id"))?;
                let name = a.name.clone();
                self.with_tx(|tx| crate::accounts::rename(tx, id, name.as_deref()))?;
                Ok(Value::Null)
            }
            "session_account" => {
                let (src, id) = (need(a.source, "source")?, need(a.session_id, "sessionId")?);
                self.with_read(|db| to_value(crate::accounts::of_session(&db.conn, &src, &id)?))
            }
            "folder_costs" => self.cached_read(cmd, f, mode, |db| {
                to_value(crate::code::folders(&db.conn, f, mode)?)
            }),
            "phone_status" => to_value(self.phone_status()),
            "phone_link" => {
                let s = self.settings();
                if !s.phone_view {
                    return Err(anyhow!("phone view is off"));
                }
                let port = self.phone_status().port;
                let base = self
                    .phone_base(port)
                    .ok_or_else(|| anyhow!("this computer has no local network address"))?;
                let now = self.now();
                let (token, expires_at) = self
                    .phone
                    .lock()
                    .unwrap()
                    .pairing
                    .lock()
                    .unwrap()
                    .new_link(now, s.phone_link_minutes)?;
                let url = format!("{base}/pair?t={token}");
                to_value(crate::phone::PhoneLink {
                    svg: crate::phone::qr_svg(&url)?,
                    url,
                    expires_at,
                })
            }
            "phone_disconnect_all" => {
                self.phone.lock().unwrap().pairing.lock().unwrap().clear();
                Ok(Value::Null)
            }
            "phone_summary" => self.phone_summary(),
            "phone_page" => {
                let s = self.settings();
                to_value(crate::phone::page(s.lang()).replace("__STATE__", "ok"))
            }
            "local_models" => {
                let prices = self.prices();
                self.cached_read(cmd, f, mode, |db| {
                    to_value(crate::local::models(&db.conn, f, &prices)?)
                })
            }
            "local_status" => {
                let s = self.settings();
                to_value(self.local.lock().unwrap().status(&s))
            }
            "languages" => {
                let demo = self.now_override.is_some();
                self.cached_read(cmd, f, mode, |db| {
                    to_value(if demo {
                        crate::code::languages_with(&db.conn, f, mode, crate::demo::demo_stack)?
                    } else {
                        crate::code::languages(&db.conn, f, mode)?
                    })
                })
            }
            "survival" => {
                let on = self.settings().git_link;
                let now = self.now();
                self.cached_read(cmd, f, mode, |db| {
                    let mut s = crate::survival::survival(&db.conn, f, now)?;
                    s.git_link = on;
                    to_value(s)
                })
            }
            "work_types" => self.with_read(|db| {
                to_value(tags::work_types(
                    &db.conn,
                    f,
                    mode,
                    a.granularity.unwrap_or(Granularity::Day),
                    cal,
                )?)
            }),
            // ---------------------------------------------------------------- limits & money
            "limits" => self.with_read(|db| to_value(query::limits(&db.conn, self.now())?)),
            "limits_accounts" => self.with_read(|db| {
                let mut all = query::limits_by_account(&db.conn, self.now())?;
                all.retain(|w| !w.current);
                to_value(all)
            }),
            "cloud_status" => {
                let s = self.settings();
                let bucketer = self.bucketer();
                let now = self.now();
                self.with_read(|db| {
                    let setting = |k: &str| -> Result<Option<String>> {
                        Ok(db.get_setting(k)?.filter(|e| !e.is_empty()))
                    };
                    let (sessions, cost): (i64, f64) = db.conn.query_row(
                        "SELECT COUNT(DISTINCT session_id), COALESCE(SUM(COALESCE(cost_reported, cost_api)), 0)
                         FROM usage_event WHERE source = 'claude_code' AND dedup_key LIKE 'cloud:%'",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?;
                    let tasks = crate::cloud::task_counts(
                        &db.conn,
                        crate::cloud::CODEX_TASKS,
                        now,
                        &bucketer,
                    )?;
                    let (on, codex) = (s.claude_cloud_sessions, s.codex_cloud_tasks);
                    Ok(json!({
                        "claude": {
                            "enabled": on,
                            "sessions": sessions,
                            "cost": cost,
                            "listed": setting(CLOUD_LISTED)?.and_then(|v| v.parse::<i64>().ok()),
                            "okAt": setting(CLOUD_OK_AT)?.and_then(|v| v.parse::<i64>().ok()),
                            "error": if on { setting(CLOUD_ERROR)? } else { None },
                            "errorKind": if on { setting(CLOUD_ERROR_KIND)? } else { None },
                        },
                        "codex": {
                            "enabled": codex,
                            "total": tasks.total,
                            "last7": tasks.last7,
                            "last30": tasks.last30,
                            "failed": tasks.failed,
                            "okAt": setting(CODEX_TASKS_OK_AT)?.and_then(|v| v.parse::<i64>().ok()),
                            "error": if codex { setting(CODEX_TASKS_ERROR)? } else { None },
                            "errorKind": if codex { setting(CODEX_TASKS_ERROR_KIND)? } else { None },
                        },
                    }))
                })
            }
            "claude_limits_status" => {
                let s = self.settings();
                let now = self.now();
                self.with_read(|db| {
                    let recent: bool = db.conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM usage_event WHERE source = 'claude_code' AND ts >= ?1)",
                        [now - query::LIMITS_IDLE_DAYS * 86_400_000],
                        |r| r.get(0),
                    )?;
                    let statusline: bool = db.conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM limit_snapshot WHERE tool = 'claude_code' AND origin = 'claude_statusline')",
                        [],
                        |r| r.get(0),
                    )?;
                    let windows = query::limits(&db.conn, now)?;
                    let origins: Vec<&str> = windows
                        .iter()
                        .filter(|w| w.tool == crate::sources::claude_code::ID)
                        .map(|w| w.origin.as_str())
                        .collect();
                    // Where the Claude windows shown now come from.
                    let source = if origins.contains(&query::API_ORIGIN) {
                        "api"
                    } else if origins.is_empty() {
                        "none"
                    } else {
                        "statusline"
                    };
                    let setting = |k: &str| -> Result<Option<String>> {
                        Ok(db.get_setting(k)?.filter(|e| !e.is_empty()))
                    };
                    Ok(json!({
                        "recentUsage": recent,
                        "statusline": statusline,
                        "network": s.claude_oauth_limits,
                        "source": source,
                        "error": if s.claude_oauth_limits { setting(CLAUDE_LIMITS_ERROR)? } else { None },
                        "errorKind": if s.claude_oauth_limits { setting(CLAUDE_LIMITS_ERROR_KIND)? } else { None },
                        "okAt": setting(CLAUDE_LIMITS_OK_AT)?.and_then(|v| v.parse::<i64>().ok()),
                    }))
                })
            }
            "resets" => {
                let now = self.now();
                let tool = a.tool.clone();
                let bucketer = self.bucketer();
                let prices = self.prices();
                self.with_read(|db| {
                    let claude = crate::sources::claude_code::ID;
                    let banked = resets::banked_at(&db.conn, claude, i64::MAX)?;
                    let c = alerts::Ctx {
                        settings: &s,
                        prices: &prices,
                        bucketer: &bucketer,
                        now,
                    };
                    let spend_hints: Vec<Value> = match &banked {
                        Some((_, b)) => alerts::spend_hints(&db.conn, &c, b)?
                            .into_iter()
                            .map(|h| json!({ "tool": h.window.tool, "window": h.window.window,
                                             "usedPercent": h.window.used_percent, "resetsIn": h.resets_in }))
                            .collect(),
                        None => Vec::new(),
                    };
                    let fallback = alerts::fallback_reason(&db.conn, &c)?;
                    let extra = resets::extra(&db.conn, claude)?;
                    Ok(json!({
                        "banked": banked.map(|(at, b)| json!({
                            "observedAt": at,
                            "available": b.available(),
                            "saved": b.saved(now),
                            "eligible": b.eligible,
                            "ineligibleReason": b.ineligible_reason,
                            "grants": b.grants.iter().map(|g| json!({
                                "grant": g,
                                "available": g.available(b.eligible),
                            })).collect::<Vec<_>>(),
                        })),
                        "extra": extra.map(|(at, e)| json!({ "observedAt": at, "extra": e })),
                        "extraForecast": resets::extra_forecast(&db.conn, claude, &bucketer, now)?,
                        "bonus": resets::bonus(&db.conn, tool.as_deref(), now)?,
                        "unused": {
                            "week": resets::unused(&db.conn, now - 7 * 86_400_000, now)?,
                            "month": resets::unused(&db.conn, now - 30 * 86_400_000, now)?,
                        },
                        "spendHints": spend_hints,
                        "fallbackReason": fallback,
                    }))
                })
            }
            "reset_timeline" => {
                let now = self.now();
                let days = a.days.unwrap_or(90).clamp(1, 3650);
                let kind = match a.kind.as_deref() {
                    Some("scheduled") => Some(resets::ResetKind::Scheduled),
                    Some("unscheduled") => Some(resets::ResetKind::Unscheduled),
                    Some("banked") => Some(resets::ResetKind::Banked),
                    _ => None,
                };
                let tool = a.tool.clone().filter(|t| !t.is_empty());
                self.with_read(|db| {
                    let mut rows = resets::list(&db.conn, now - days * 86_400_000, now, kind)?;
                    if let Some(t) = &tool {
                        rows.retain(|r| &r.tool == t);
                    }
                    to_value(rows)
                })
            }
            "limit_heatmap" => {
                let now = self.now();
                let days = a.days.unwrap_or(28).clamp(1, 365);
                let tool = a
                    .tool
                    .clone()
                    .unwrap_or_else(|| crate::sources::claude_code::ID.into());
                let window = a.window.clone().unwrap_or_else(|| "5h".into());
                let bucketer = self.bucketer();
                self.with_read(|db| {
                    to_value(resets::heatmap(
                        &db.conn,
                        &tool,
                        &window,
                        &bucketer,
                        now - days * 86_400_000,
                        now,
                    )?)
                })
            }
            "claude_limits_error" => self.with_read(|db| {
                to_value(
                    db.get_setting(CLAUDE_LIMITS_ERROR)?
                        .filter(|e| !e.is_empty()),
                )
            }),
            "forecast" => {
                let frac = self.day_fraction();
                let tool = a.tool.as_deref().filter(|t| !t.is_empty());
                self.with_read(|db| {
                    let windows = query::limits(&db.conn, self.now())?;
                    Ok(json!({
                        "month": forecast::month_forecast(&db.conn, mode, cal.today, frac, tool)?,
                        "limits": forecast::limit_forecasts(&db.conn, &windows, self.now())?,
                    }))
                })
            }
            "achievements" => {
                let s = self.settings();
                let b = self.bucketer();
                self.with_read(|db| to_value(achievements::list(&db.conn, &s, &b)?))
            }
            "wrapped" => {
                let year = a.year.ok_or_else(|| anyhow!("missing year"))?;
                let b = self.bucketer();
                self.with_read(|db| {
                    to_value(wrapped::build(&db.conn, &s, &b, cal.today, year, a.month)?)
                })
            }
            "gif_encode" => {
                let frames = a.frames.unwrap_or_default();
                let delays = a.delays.unwrap_or_default();
                Ok(json!({ "gif": gifenc::encode_base64(&frames, &delays)? }))
            }
            // ---------------------------------------------------------------- data files
            "data_export" => {
                let d = a.dataset.ok_or_else(|| anyhow!("missing dataset"))?;
                let fmt = a.format.unwrap_or(DataFormat::Csv);
                let all = Filters::default();
                let ff = if a.all.unwrap_or(false) { &all } else { f };
                let path = a
                    .path
                    .as_deref()
                    .filter(|p| !p.is_empty())
                    .map(PathBuf::from);
                self.with_read(|db| {
                    to_value(data::export_to(
                        &db.conn,
                        d,
                        fmt,
                        ff,
                        s.export_hide_projects || mask.is_some(),
                        path.as_deref(),
                    )?)
                })
            }
            "backup_create" => {
                let dest = match a.path.as_deref().filter(|p| !p.is_empty()) {
                    Some(p) => PathBuf::from(p),
                    None => data::backups_dir(&self.data_dir()).join(data::backup_name(self.now())),
                };
                self.with_read(|db| data::backup(&db.conn, &dest))?;
                let bytes = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
                Ok(json!({ "path": dest.to_string_lossy(), "bytes": bytes }))
            }
            "backup_list" => to_value(self.backup_list()),
            "backup_restore" => {
                let src = need(a.path.clone(), "path")?;
                self.restore_from(Path::new(&src))?;
                Ok(Value::Null)
            }
            "wipe_all" => {
                self.wipe_all()?;
                Ok(Value::Null)
            }
            // ---------------------------------------------------------------- weekly reports
            "reports" => self.with_read(|db| to_value(report::list(&db.conn)?)),
            "report" => {
                let week = need(a.week.clone(), "week")?;
                self.with_read(|db| to_value(report::get(&db.conn, &week)?))
            }
            "report_render" => {
                let week = need(a.week.clone(), "week")?;
                let r = self
                    .with_read(|db| report::get(&db.conn, &week))?
                    .ok_or_else(|| anyhow!("no report for {week}"))?;
                let r = match mask {
                    Some(m) => m.typed(&r)?,
                    None => r,
                };
                let lang = pick_lang(a.lang.as_deref(), &s);
                let (md, html) = report::file_names(&week);
                Ok(json!({
                    "markdown": report::markdown(&r, &s, lang),
                    "html": report::html(&r, &s, lang),
                    "mdName": md,
                    "htmlName": html,
                }))
            }
            "report_write" => {
                let week = need(a.week.clone(), "week")?;
                let dir = a
                    .path
                    .clone()
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| s.report_folder.clone());
                if dir.trim().is_empty() {
                    bail!("choose a folder for report files in Settings");
                }
                let r = self
                    .with_read(|db| report::get(&db.conn, &week))?
                    .ok_or_else(|| anyhow!("no report for {week}"))?;
                let r = match mask {
                    Some(m) => m.typed(&r)?,
                    None => r,
                };
                let (md, html) = report::write_files(
                    &r,
                    &s,
                    pick_lang(a.lang.as_deref(), &s),
                    Path::new(dir.trim()),
                )?;
                Ok(json!({ "markdown": md.to_string_lossy(), "html": html.to_string_lossy() }))
            }
            "report_build" => {
                // Build (or rebuild) the report of one week now: `day` is any day in it.
                let day = a.day.unwrap_or(cal.today - 7);
                let from = query::bucket_start(day, Granularity::Week, s.week_starts_monday);
                let b = self.bucketer();
                let prices = self.prices();
                let now = self.now();
                let db = self.write.lock().unwrap();
                let r = report::build(&db.conn, &s, &prices, &b, from, now)?;
                report::store(&db.conn, &r)?;
                to_value(r)
            }
            "city" => {
                let year = a.year.unwrap_or_else(|| {
                    chrono::Datelike::year(&crate::tz::date_from_day(cal.today))
                });
                self.with_read(|db| to_value(city::data(&db.conn, &s, year)?))
            }
            "city_stl" => {
                let year = a.year.unwrap_or_else(|| {
                    chrono::Datelike::year(&crate::tz::date_from_day(cal.today))
                });
                let d = self.with_read(|db| city::data(&db.conn, &s, year))?;
                let o = city::StlOptions {
                    metric: a.metric_city.unwrap_or(s.city_metric),
                    scale: a.scale.unwrap_or(s.city_scale),
                    length_mm: s.city_length_mm,
                    year_text: s.city_year_text,
                };
                let m = city::mesh(&d, &o);
                let bytes = city::stl(&m, &format!("city {year}"));
                let (lo, hi) = m.bounds();
                use base64::Engine as _;
                Ok(json!({
                    "name": format!("myaistats-city-{year}.stl"),
                    "triangles": m.tris.len(),
                    "size": [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]],
                    "base64": base64::engine::general_purpose::STANDARD.encode(bytes),
                }))
            }
            "card_svg" => {
                // Preview: options from the request override the saved ones.
                let lang = pick_lang(a.lang.as_deref(), &s);
                let mut o = card::CardOptions::from_settings(&s, lang);
                if let Some(t) = a.theme {
                    o.theme = t;
                }
                if let Some(c) = a.show_cost {
                    o.show_cost = c;
                }
                let d = self.with_read(|db| card::data(&db.conn, &s, cal.today))?;
                let svg = card::render(&d, &o);
                Ok(json!({
                    "bytes": svg.len(),
                    "svg": svg,
                    "snippet": card::markdown_snippet(&s.card_path),
                }))
            }
            "card_save" => {
                let path = a
                    .path
                    .clone()
                    .filter(|p| !p.trim().is_empty())
                    .unwrap_or_else(|| s.card_path.clone());
                if path.trim().is_empty() {
                    bail!("choose where to save the card");
                }
                let lang = pick_lang(a.lang.as_deref(), &s);
                let d = self.with_read(|db| card::data(&db.conn, &s, cal.today))?;
                let svg = card::render(&d, &card::CardOptions::from_settings(&s, lang));
                card::save(&svg, Path::new(path.trim()))?;
                Ok(json!({ "path": path.trim(), "bytes": svg.len() }))
            }
            "wrapped_periods" => self.with_read(|db| to_value(wrapped::periods(&db.conn)?)),
            "anomalies" => {
                let to = f.to_day.unwrap_or(cal.today).min(cal.today);
                let from = f.from_day.unwrap_or(to - 90).max(to - 400);
                self.with_read(|db| {
                    to_value(anomaly::detect(
                        &db.conn,
                        mode,
                        cal.today,
                        from,
                        to,
                        s.anomaly_min_usd,
                    )?)
                })
            }
            "anomaly_dismiss" => {
                let day = a.day.ok_or_else(|| anyhow!("missing day"))?;
                let tool = a.tool.as_deref().filter(|t| !t.is_empty());
                anomaly::dismiss(&self.write.lock().unwrap().conn, day, tool, self.now())?;
                Ok(Value::Null)
            }
            "session_context" => {
                let (src, id) = (need(a.source, "source")?, need(a.session_id, "sessionId")?);
                let prices = self.prices();
                self.with_read(|db| {
                    to_value(context::session_report(
                        &db.conn,
                        &prices,
                        &s.context_overrides,
                        &src,
                        &id,
                        s.context_warn_pct,
                    )?)
                })
            }
            "tray" => {
                let (prices, bucketer) = (self.prices(), self.bucketer());
                let c = alerts::Ctx {
                    settings: &s,
                    prices: &prices,
                    bucketer: &bucketer,
                    now: self.now(),
                };
                self.with_read(|db| to_value(alerts::tray(&db.conn, &c)?))
            }
            // ---------------------------------------------------------------- status-line helper
            "statusline_status" => Ok(json!({
                "available": self.helper_exe.read().unwrap().is_some(),
                "helpers": statusline::status(&self.env, &self.data_dir()),
            })),
            "statusline_plan" => {
                let (tool, path) = self.helper_target(&a.tool, &a.path)?;
                to_value(statusline::plan(&path, tool, &self.helper_command(tool)?)?)
            }
            "statusline_install" => {
                let p = a.plan.ok_or_else(|| anyhow!("missing plan"))?;
                // Only the files we offer, and only with our own command.
                let (tool, path) =
                    self.helper_target(&Some(p.tool.arg().into()), &Some(p.path.clone()))?;
                let fresh = statusline::plan(&path, tool, &self.helper_command(tool)?)?;
                if fresh != p {
                    bail!("the settings file changed; review the change again");
                }
                let cfg = HelperConfig {
                    previous: fresh.previous_command.clone(),
                    warn_cost_usd: s.statusline_warn_usd,
                    context_warn_pct: s.context_warn_pct,
                    warnings: s.statusline_warnings,
                };
                statusline::install(&self.data_dir(), &fresh, &cfg)?;
                Ok(Value::Null)
            }
            "statusline_uninstall" => {
                let (tool, path) = self.helper_target(&a.tool, &a.path)?;
                to_value(statusline::uninstall(&self.data_dir(), tool, &path)?)
            }
            // ---------------------------------------------------------------- MCP server (F7)
            "mcp_status" => {
                let (exe, available) = self.mcp_exe();
                Ok(json!({
                    "available": available,
                    "command": crate::mcp::install::add_command(&exe, &self.db_path, cfg!(windows)),
                    "targets": crate::mcp::install::status(&self.env, &self.data_dir()),
                }))
            }
            "mcp_plan" => {
                let (exe, available) = self.mcp_exe();
                if !available {
                    bail!("the MCP server is not available in this build");
                }
                let path = self.mcp_target(&a.path)?;
                to_value(crate::mcp::install::plan(&path, &exe, &self.db_path)?)
            }
            "mcp_install" => {
                let p = a.mcp_plan.ok_or_else(|| anyhow!("missing plan"))?;
                let (exe, available) = self.mcp_exe();
                if !available {
                    bail!("the MCP server is not available in this build");
                }
                let path = self.mcp_target(&Some(p.path.clone()))?;
                debug_assert_eq!(path.to_string_lossy(), p.path);
                crate::mcp::install::install(&self.data_dir(), &p, &exe, &self.db_path)?;
                Ok(Value::Null)
            }
            "mcp_uninstall" => {
                let path = self.mcp_target(&a.path)?;
                to_value(crate::mcp::install::uninstall(&self.data_dir(), &path)?)
            }
            "budgets" => self.with_read(|db| {
                let start = self.bucketer().day_start_ms(cal.today);
                let frac = (self.now() - start) as f64 / 86_400_000.0;
                to_value(query::budget_status(
                    &db.conn,
                    mode,
                    cal.today,
                    cal.week_starts_monday,
                    frac,
                )?)
            }),
            "budget_save" => {
                let b = a.budget.ok_or_else(|| anyhow!("missing budget"))?;
                to_value(query::save_budget(&self.write.lock().unwrap().conn, &b)?)
            }
            "budget_delete" => {
                query::delete_budget(
                    &self.write.lock().unwrap().conn,
                    a.id.ok_or_else(|| anyhow!("missing id"))?,
                )?;
                Ok(Value::Null)
            }
            "subscriptions" => self.with_read(|db| {
                Ok(json!({
                    "plans": query::subscriptions(&db.conn)?,
                    "value": query::subscription_value(&db.conn, cal.today)?,
                }))
            }),
            "subscription_save" => {
                let sub = a
                    .subscription
                    .ok_or_else(|| anyhow!("missing subscription"))?;
                to_value(query::save_subscription(
                    &self.write.lock().unwrap().conn,
                    &sub,
                )?)
            }
            "subscription_delete" => {
                query::delete_subscription(
                    &self.write.lock().unwrap().conn,
                    a.id.ok_or_else(|| anyhow!("missing id"))?,
                )?;
                Ok(Value::Null)
            }
            // ---------------------------------------------------------------- settings
            "settings_get" => to_value(s),
            "settings_set" => {
                let new = a.settings.ok_or_else(|| anyhow!("missing settings"))?;
                let tz_changed = new.tz_name() != s.tz_name();
                let download_turned_on = new.price_download && !s.price_download;
                let git_off = s.git_link && !new.git_link;
                let git_on = !s.git_link && new.git_link;
                let hide_changed = s.git_hide_subjects != new.git_hide_subjects;
                if (
                    &new.card_path,
                    new.card_theme,
                    new.card_show_cost,
                    new.card_auto,
                    &new.language,
                ) != (
                    &s.card_path,
                    s.card_theme,
                    s.card_show_cost,
                    s.card_auto,
                    &s.language,
                ) {
                    // Write the card again on the next tick with the new options.
                    *self.last_card.lock().unwrap() = i64::MIN;
                }
                {
                    let mut db = self.write.lock().unwrap();
                    new.save(&db)?;
                    let stored = AppSettings::load(&db);
                    statusline::update_thresholds(
                        &self.data_dir(),
                        stored.statusline_warn_usd,
                        stored.context_warn_pct,
                        stored.statusline_warnings,
                    );
                    *self.settings.write().unwrap() = stored;
                    if tz_changed {
                        db.rebucket_all(&self.bucketer())?;
                    }
                }
                if download_turned_on {
                    let _ = self.refresh_prices(false);
                }
                if git_off {
                    self.with_tx(git::clear)?;
                } else if hide_changed {
                    let hide = new.git_hide_subjects;
                    self.with_tx(|tx| git::set_hide_subjects(tx, hide))?;
                }
                if (git_on || (hide_changed && !new.git_hide_subjects)) && new.git_link {
                    let _ = self.git_sync(true);
                }
                let _ = self.local_sync();
                self.phone_sync();
                to_value(self.settings())
            }
            // ---------------------------------------------------------------- sources & scan
            "sources" => {
                let report = self.last_report();
                self.with_read(|db| {
                    to_value(settings::sources_overview(db, &self.env, report.as_ref())?)
                })
            }
            "source_set_enabled" => {
                let src = need(a.source, "source")?;
                settings::set_source_enabled(
                    &self.write.lock().unwrap(),
                    &src,
                    a.enabled.unwrap_or(true),
                )?;
                Ok(Value::Null)
            }
            "source_add_path" => {
                let (src, path) = (need(a.source, "source")?, need(a.path, "path")?);
                settings::add_source_path(&self.write.lock().unwrap(), &src, &path, a.machine)?;
                Ok(Value::Null)
            }
            "source_remove_path" => {
                let (src, path) = (need(a.source, "source")?, need(a.path, "path")?);
                settings::remove_source_path(&self.write.lock().unwrap(), &src, &path)?;
                Ok(Value::Null)
            }
            "source_forget" => {
                let src = need(a.source, "source")?;
                self.write.lock().unwrap().delete_source(&src)?;
                Ok(Value::Null)
            }
            // ---------------------------------------------------------------- plugins (F4)
            #[cfg(feature = "plugins")]
            "plugins" => self.with_read(|db| to_value(crate::plugins::list(db, &self.data_dir())?)),
            #[cfg(feature = "plugins")]
            "plugin_add" => {
                let wasm = match (&a.path, &a.wasm_base64) {
                    (Some(p), _) => crate::plugins::read_wasm(Path::new(p))?,
                    (None, Some(b)) => {
                        use base64::Engine as _;
                        base64::engine::general_purpose::STANDARD
                            .decode(b.trim())
                            .context("the plugin file is not valid base64")?
                    }
                    _ => bail!("missing plugin file"),
                };
                let now = self.now();
                let m = self.with_plugins(|reg| {
                    crate::plugins::add(
                        reg,
                        &self.write.lock().unwrap(),
                        &self.data_dir(),
                        &wasm,
                        now,
                    )
                })?;
                Ok(json!({ "id": m.id, "name": m.name, "version": m.version }))
            }
            #[cfg(feature = "plugins")]
            "plugin_set_enabled" => {
                let id = need(a.plugin, "plugin")?;
                crate::plugins::set_enabled(
                    &self.write.lock().unwrap(),
                    &self.data_dir(),
                    &id,
                    a.enabled.unwrap_or(false),
                )?;
                Ok(Value::Null)
            }
            #[cfg(feature = "plugins")]
            "plugin_add_folder" => {
                let (id, path) = (need(a.plugin, "plugin")?, need(a.path, "path")?);
                crate::plugins::add_folder(&self.write.lock().unwrap(), &id, Path::new(&path))?;
                Ok(Value::Null)
            }
            #[cfg(feature = "plugins")]
            "plugin_remove_folder" => {
                let (id, path) = (need(a.plugin, "plugin")?, need(a.path, "path")?);
                crate::plugins::remove_folder(&self.write.lock().unwrap(), &id, &path)?;
                Ok(Value::Null)
            }
            #[cfg(feature = "plugins")]
            "plugin_remove" => {
                let id = need(a.plugin, "plugin")?;
                crate::plugins::remove(&mut self.write.lock().unwrap(), &self.data_dir(), &id)?;
                Ok(Value::Null)
            }
            "scan" => to_value(self.scan(&|_| {})?),
            "scan_cancel" => {
                self.cancel_scan();
                Ok(Value::Null)
            }
            "scan_report" => to_value(self.last_report()),
            "app_info" => to_value(self.app_info(self.now_override.is_some())?),
            // ---------------------------------------------------------------- prices
            "prices_refresh" => to_value(self.refresh_prices(a.force.unwrap_or(true))?),
            "price_overrides" => to_value(self.write.lock().unwrap().price_overrides()?),
            "price_lookup" => {
                let model = need(a.model, "model")?;
                let book = self.prices();
                let r = book.resolve(&model);
                let p = r.as_ref().and_then(|r| book.price_of(r)).cloned();
                Ok(json!({ "resolved": r, "price": p }))
            }
            "price_override_set" => {
                let model = need(a.model, "model")?;
                let price = a.price.ok_or_else(|| anyhow!("missing price"))?;
                self.write
                    .lock()
                    .unwrap()
                    .set_price_override(&model, &price)?;
                self.reload_prices(true)?;
                Ok(Value::Null)
            }
            "price_override_delete" => {
                let model = need(a.model, "model")?;
                self.write.lock().unwrap().delete_price_override(&model)?;
                self.reload_prices(true)?;
                Ok(Value::Null)
            }
            // ---------------------------------------------------------------- import
            "import_preview" => to_value(import::preview(Path::new(&need(a.path, "path")?))?),
            "import_file" => {
                let path = need(a.path, "path")?;
                let mapping = a.mapping.ok_or_else(|| anyhow!("missing mapping"))?;
                let prices = self.prices();
                let mut db = self.write.lock().unwrap();
                to_value(import::import_into_db(
                    &mut db,
                    Path::new(&path),
                    &mapping,
                    &self.bucketer(),
                    &prices,
                )?)
            }
            // ---------------------------------------------------------------- ccusage / Tokscale
            "interop_preview" => {
                let (p, name) = self.interop_parse(&a)?;
                let mut out = self.with_read(|db| interop::preview(&db.conn, &p))?;
                out.needs_tool = p.needs_tool;
                Ok(json!({ "name": name, "preview": out }))
            }
            "interop_import" => {
                let (p, name) = self.interop_parse(&a)?;
                let out = {
                    let mut db = self.write.lock().unwrap();
                    for (model, price) in &p.prices {
                        db.set_price_override(model, price)?;
                    }
                    let tx = db.transaction()?;
                    let mut out = interop::import(&tx, &p, &name, self.now())?;
                    tx.commit()?;
                    out.needs_tool = p.needs_tool;
                    out
                };
                if !p.prices.is_empty() {
                    self.reload_prices(true)?;
                }
                to_value(out)
            }
            "interop_batches" => self.with_read(|db| to_value(interop::batches(&db.conn)?)),
            "interop_delete" => {
                let id = a.id.ok_or_else(|| anyhow!("missing id"))?;
                let mut db = self.write.lock().unwrap();
                let tx = db.transaction()?;
                interop::remove(&tx, id)?;
                tx.commit()?;
                Ok(Value::Null)
            }
            "interop_export" => {
                let fmt = a
                    .export_format
                    .ok_or_else(|| anyhow!("missing exportFormat"))?;
                let all = Filters::default();
                let ff = if a.all.unwrap_or(false) { &all } else { f };
                let now = self.now();
                let text = self.with_read(|db| {
                    interop::export(&db.conn, fmt, ff, s.cost_mode, s.export_hide_projects, now)
                })?;
                let bytes = text.len();
                match a.path.as_deref().filter(|p| !p.is_empty()) {
                    Some(p) => {
                        crate::statusline::write_atomic(Path::new(p), text.as_bytes())?;
                        Ok(json!({ "path": p, "bytes": bytes, "name": fmt.file_name() }))
                    }
                    None => Ok(json!({ "text": text, "bytes": bytes, "name": fmt.file_name() })),
                }
            }
            _ => bail!("unknown command: {cmd}"),
        }
    }

    /// Read and parse a ccusage or Tokscale file given by path (desktop) or content (browser).
    fn interop_parse(&self, a: &Args) -> Result<(interop::Parsed, String)> {
        const MAX: u64 = 64 * 1024 * 1024;
        let (text, name) = match (&a.text, a.path.as_deref().filter(|p| !p.is_empty())) {
            (Some(t), _) => (
                t.clone(),
                a.name.clone().unwrap_or_else(|| "import.json".into()),
            ),
            (None, Some(p)) => {
                let path = Path::new(p);
                if std::fs::metadata(path)?.len() > MAX {
                    bail!("the file is larger than 64 MB");
                }
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "import.json".into());
                (std::fs::read_to_string(path)?, name)
            }
            (None, None) => bail!("missing path"),
        };
        let opts = interop::ParseOptions {
            tool: a.tool.clone().filter(|t| !t.is_empty()),
        };
        Ok((interop::parse_text(&text, &self.bucketer(), &opts)?, name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incognito_masks_every_data_command() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::with_home(dir.path(), crate::env::Os::Linux);
        let mut core = Core::open(&dir.path().join("t.db"), env).unwrap();
        core.now_override = Some(1_765_000_000_000);
        {
            let mut db = core.write.lock().unwrap();
            let b = core.bucketer();
            crate::demo::generate(&mut db, 3_000, 60, core.now(), 7, &b, &core.prices()).unwrap();
        }
        let facets = core.call("facets", Value::Null).unwrap();
        let names: Vec<String> = facets["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap().to_string())
            .collect();
        assert!(names.len() >= 5);
        let year = chrono::Datelike::year(&crate::tz::date_from_day(core.calendar().today));
        let session = core
            .call(
                "sessions",
                json!({ "query": { "sort": "cost", "ascending": false, "offset": 0, "limit": 5 } }),
            )
            .unwrap()["rows"][0]
            .clone();
        let plain_totals = core
            .call("totals", json!({ "filters": { "projects": [names[0]] } }))
            .unwrap();

        let mut st = core.settings();
        st.incognito = true;
        core.call("settings_set", json!({ "settings": st }))
            .unwrap();
        let week = core.call("report_build", json!({})).unwrap();
        let week = week["week"].as_str().map(str::to_string);
        assert!(week.is_some());

        let mut commands: Vec<(&str, Value)> = vec![
            ("facets", Value::Null),
            ("overview", json!({})),
            ("breakdown", json!({ "dimension": "project" })),
            ("breakdown", json!({ "dimension": "machine" })),
            ("split_series", json!({ "dimension": "project" })),
            ("projects", json!({})),
            (
                "sessions",
                json!({ "query": { "sort": "cost", "ascending": false, "offset": 0, "limit": 500 } }),
            ),
            ("code_stats", json!({})),
            ("active_hours", json!({})),
            ("search", json!({ "text": "router" })),
            ("search", json!({ "text": "demo" })),
            ("agent_loops", json!({})),
            ("heavy_files", json!({})),
            ("agent_actions", json!({})),
            ("line_cost", json!({})),
            ("efficiency", json!({})),
            ("waiting", json!({})),
            ("speed_days", json!({})),
            ("best_start", json!({})),
            ("work_kinds", json!({})),
            ("folder_costs", json!({})),
            ("languages", json!({})),
            ("survival", json!({})),
            ("accounts", Value::Null),
            ("limits", Value::Null),
            ("limits_accounts", Value::Null),
            ("phone_summary", Value::Null),
            (
                "session_work",
                json!({ "source": "claude_code", "sessionId": "demo-spike-session" }),
            ),
            (
                "session_tree",
                json!({ "source": "claude_code", "sessionId": "demo-spike-session" }),
            ),
            ("wrapped", json!({ "year": year })),
            ("city", json!({ "year": year })),
            ("anomalies", json!({})),
            ("tag_rules", Value::Null),
            ("reports", Value::Null),
            ("app_info", Value::Null),
            (
                "data_export",
                json!({ "dataset": "sessions", "format": "json" }),
            ),
            (
                "session_tags",
                json!({ "source": "claude_code", "sessionId": "demo-spike-session" }),
            ),
        ];
        if let Some(w) = &week {
            commands.push(("report", json!({ "week": w })));
            commands.push(("report_render", json!({ "week": w })));
        }
        let mut strings = Vec::new();
        fn collect(v: &Value, out: &mut Vec<String>) {
            match v {
                Value::String(s) => out.push(s.clone()),
                Value::Array(a) => a.iter().for_each(|x| collect(x, out)),
                Value::Object(o) => o.values().for_each(|x| collect(x, out)),
                _ => {}
            }
        }
        for (cmd, args) in &commands {
            let v = core
                .call(cmd, args.clone())
                .unwrap_or_else(|e| panic!("{cmd}: {e}"));
            let text = v.to_string();
            assert!(!text.contains("/home/demo"), "{cmd} leaks a path");
            assert!(
                !text.contains("example.com")
                    && !text.contains("example.org")
                    && !text.contains("Example Corp"),
                "{cmd} leaks an account"
            );
            assert!(!text.contains("request router"), "{cmd} leaks a note");
            assert!(
                !text.contains(dir.path().to_str().unwrap()),
                "{cmd} leaks the home folder"
            );
            collect(&v, &mut strings);
        }
        for s in &strings {
            assert!(!names.contains(s), "a project name is shown: {s}");
        }
        assert!(strings.iter().any(|s| s == "Project A"));
        // Rendered report text uses aliases too.
        if week.is_some() {
            let r = core.call("report_render", json!({ "week": week })).unwrap();
            let html = r["html"].as_str().unwrap();
            assert!(!names
                .iter()
                .any(|n| n.contains('-') && html.contains(n.as_str())));
        }

        // Aliases sent back by the UI select the real data.
        let alias = core.mask().unwrap().project(&names[0]).unwrap().to_string();
        let masked_totals = core
            .call("totals", json!({ "filters": { "projects": [alias] } }))
            .unwrap();
        assert_eq!(masked_totals, plain_totals);
        // A shortened session id opens the session.
        let rows = core
            .call(
                "sessions",
                json!({ "query": { "sort": "cost", "ascending": false, "offset": 0, "limit": 5 } }),
            )
            .unwrap();
        let short = rows["rows"][0]["sessionId"].as_str().unwrap().to_string();
        assert!(short.ends_with('…'));
        let detail = core
            .call(
                "session_detail",
                json!({ "source": session["source"], "sessionId": short }),
            )
            .unwrap();
        assert_eq!(detail["session"]["cost"], session["cost"]);
        // Notes cannot be edited while incognito is on; nothing stored changed.
        assert!(core
            .call(
                "note_set",
                json!({ "source": "claude_code", "sessionId": "demo-spike-session", "note": "x" })
            )
            .is_err());
        st.incognito = false;
        core.call("settings_set", json!({ "settings": st }))
            .unwrap();
        let tags = core
            .call(
                "session_tags",
                json!({ "source": "claude_code", "sessionId": "demo-spike-session" }),
            )
            .unwrap();
        assert!(tags["note"].as_str().unwrap().contains("request router"));
    }

    #[test]
    fn dispatch_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::with_home(dir.path(), crate::env::Os::Linux);
        let mut core = Core::open(&dir.path().join("t.db"), env).unwrap();
        core.now_override = Some(1_765_000_000_000);
        {
            let mut db = core.write.lock().unwrap();
            let b = core.bucketer();
            crate::demo::generate(&mut db, 3_000, 60, core.now(), 7, &b, &core.prices()).unwrap();
        }
        let v = core.call("overview", json!({ "filters": {} })).unwrap();
        assert!(v["allTime"]["tokens"]["total"].as_i64().unwrap() > 0);
        let v = core
            .call(
                "breakdown",
                json!({ "filters": { "sources": ["codex"] }, "dimension": "model" }),
            )
            .unwrap();
        assert!(v
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["key"].as_str().unwrap().starts_with("gpt")));
        let v = core
            .call(
                "sessions",
                json!({ "query": { "sort": "cost", "limit": 5 } }),
            )
            .unwrap();
        assert_eq!(v["rows"].as_array().unwrap().len(), 5);
        let id = core
            .call(
                "budget_save",
                json!({ "budget": { "period": "monthly", "kind": "usd", "amount": 50.0 } }),
            )
            .unwrap();
        assert!(id.as_i64().unwrap() > 0);
        let v = core.call("budgets", Value::Null).unwrap();
        assert_eq!(v.as_array().unwrap().len(), 1);
        let mut st = core.settings();
        st.language = "ru".into();
        let v = core
            .call("settings_set", json!({ "settings": st }))
            .unwrap();
        assert_eq!(v["language"], "ru");
        assert!(
            core.call("limits", Value::Null)
                .unwrap()
                .as_array()
                .unwrap()
                .len()
                >= 2
        );
        assert!(core.call("nope", Value::Null).is_err());
        assert!(core.call("what_if", json!({})).is_err());
    }

    #[test]
    fn tick_writes_the_card_once_a_day_and_catches_up_reports() {
        let dir = tempfile::tempdir().unwrap();
        let now = 1_765_000_000_000; // 2025-12-06 05:46 UTC, a Saturday
        let core = live_core(dir.path(), now);
        {
            let mut db = core.write.lock().unwrap();
            let b = core.bucketer();
            crate::demo::generate(&mut db, 2_000, 60, core.now(), 7, &b, &core.prices()).unwrap();
        }
        let card = dir.path().join("profile/myaistats.svg");
        let mut st = core.settings();
        st.card_auto = true;
        st.card_path = card.to_string_lossy().into_owned();
        st.card_theme = card::CardTheme::Dark;
        core.call("settings_set", json!({ "settings": st }))
            .unwrap();
        core.tick().unwrap();
        let svg = std::fs::read_to_string(&card).unwrap();
        assert!(svg.starts_with("<svg") && svg.contains("fill=\"#16161e\""));
        // Same day: not written again.
        std::fs::remove_file(&card).unwrap();
        *core.last_achievements.lock().unwrap() = 0;
        core.tick().unwrap();
        assert!(!card.exists());
        // Missed weekly reports were built: the last four due weeks.
        let reports = core.call("reports", Value::Null).unwrap();
        assert_eq!(reports.as_array().unwrap().len(), 4);
        // The preview follows the request's theme and language.
        let v = core
            .call(
                "card_svg",
                json!({ "theme": "light", "showCost": false, "lang": "de" }),
            )
            .unwrap();
        let preview = v["svg"].as_str().unwrap();
        assert!(preview.contains("Tokens gesamt") && !preview.contains("API-Preisen"));
        assert_eq!(v["snippet"], "![MyAIStats](myaistats.svg)");
    }

    fn live_core(dir: &Path, now: i64) -> Core {
        let env = Env::with_home(dir, crate::env::Os::Linux);
        let mut core = Core::open(&dir.join("t.db"), env).unwrap();
        core.now_override = Some(now);
        let mut st = core.settings();
        st.language = "en".into();
        st.timezone = "UTC".into();
        st.context_overrides.insert("demo-model".into(), 100_000);
        core.call("settings_set", json!({ "settings": st }))
            .unwrap();
        core
    }

    #[test]
    fn tray_line_follows_appended_snapshot_lines() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let now = 1_765_000_000_000; // 05:46 UTC
        let core = live_core(dir.path(), now);
        // Limits are shown for tools in use or paid for.
        core.write
            .lock()
            .unwrap()
            .conn
            .execute(
                "INSERT INTO subscription(tool, plan, monthly_price) VALUES ('claude_code', 'Max 5x', 100)",
                [],
            )
            .unwrap();
        let file = statusline::snapshots_path(&core.data_dir(), HelperTool::Claude);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let line = |ts: i64, pct: f64| {
            format!(
                "{{\"ts\":{ts},\"rate_limits\":{{\"five_hour\":{{\"used_percentage\":{pct},\"resets_at\":{}}}}}}}\n",
                (now + 3 * 3_600_000) / 1000
            )
        };
        std::fs::write(&file, line(now - 30 * 60_000, 40.0)).unwrap();
        let first = core.tick().unwrap();
        assert!(first.limits_changed);
        assert_eq!(first.tray.limits, vec!["Claude 5h: 40% · resets in 3h"]);
        // The helper appends newer lines: the least-squares pace over the last hour (40, 50, 60%
        // at -30, -10, 0 min ≈ 38.6%/h) reaches 100% in about 62 minutes.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap();
        f.write_all(line(now - 10 * 60_000, 50.0).as_bytes())
            .unwrap();
        f.write_all(line(now, 60.0).as_bytes()).unwrap();
        let second = core.tick().unwrap();
        assert!(second.limits_changed);
        assert_eq!(
            second.tray.limits,
            vec!["Claude 5h: 60% · at this pace 100% at 06:48"]
        );
        assert!(!core.tick().unwrap().limits_changed);
    }

    #[test]
    fn growing_context_notifies_once() {
        let dir = tempfile::tempdir().unwrap();
        let now = 1_765_000_000_000;
        let core = live_core(dir.path(), now);
        let event = |n: i64| {
            let mut e = crate::model::UsageEvent::new(
                "claude_code",
                format!("req-{n}"),
                "demo-model",
                now - 3_600_000 + n * 60_000,
            );
            e.session_id = Some("session-a".into());
            e.project_path = Some("/home/demo/project-a".into());
            e.tokens = crate::model::Tokens {
                input: 2_000,
                cache_read: 8_000 * n,
                output: 300,
                ..Default::default()
            };
            e
        };
        let events: Vec<_> = (1..=12).map(event).collect();
        crate::testutil::insert(&mut core.write.lock().unwrap(), &events, "UTC");
        let n = core.tick().unwrap().notices;
        let ctx: Vec<_> = n.iter().filter(|n| n.kind == "context").collect();
        assert_eq!(ctx.len(), 1, "{n:?}");
        assert_eq!(
            ctx[0].body,
            "Claude session in project-a: 98% of the context window. Run /compact."
        );
        assert!(core.tick().unwrap().notices.is_empty());
        // More requests in the same session: still flagged, still no second notice.
        crate::testutil::insert(&mut core.write.lock().unwrap(), &[event(13)], "UTC");
        assert!(core.tick().unwrap().notices.is_empty());
        let report = core
            .call(
                "session_context",
                json!({ "source": "claude_code", "sessionId": "session-a" }),
            )
            .unwrap();
        assert_eq!(report["flagged"], true);
        assert_eq!(report["advice"], "compact");
    }

    #[test]
    fn cloud_sessions_are_counted_once_and_grow_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::with_home(dir.path(), crate::env::Os::Linux);
        let core = Core::open(&dir.path().join("t.db"), env).unwrap();
        let day = 86_400_000;
        let mut s = crate::cloud::CloudSession {
            id: "session_demo".into(),
            created_ms: 1_767_268_800_000, // 2026-01-01 12:00 UTC
            updated_ms: 1_767_268_800_000 + day,
            model: "claude-opus-4-6".into(),
            repo: Some("github.com/demo/app".into()),
            tokens: crate::model::Tokens {
                input: 1000,
                output: 2000,
                ..Default::default()
            },
            cost: 4.0,
        };
        assert!(core.store_cloud_sessions(std::slice::from_ref(&s)).unwrap());
        assert!(!core.store_cloud_sessions(std::slice::from_ref(&s)).unwrap());
        let total = |core: &Core| {
            core.call("overview", json!({ "filters": {} })).unwrap()["allTime"]["tokens"]["total"]
                .as_i64()
                .unwrap()
        };
        assert_eq!(total(&core), 3000);
        s.tokens.output += 500;
        s.cost += 1.0;
        s.updated_ms += day;
        assert!(core.store_cloud_sessions(std::slice::from_ref(&s)).unwrap());
        assert_eq!(total(&core), 3500);
        let st = core.call("cloud_status", json!({})).unwrap();
        assert_eq!(st["claude"]["enabled"], true);
        assert_eq!(st["claude"]["sessions"], 1);
        assert!((st["claude"]["cost"].as_f64().unwrap() - 5.0).abs() < 1e-9);
        assert_eq!(st["codex"]["enabled"], false);
        assert_eq!(st["codex"]["total"], 0);
        let sessions = core.call("sessions", json!({ "filters": {} })).unwrap();
        let text = sessions.to_string();
        assert!(text.contains("session_demo"), "{text}");
        // It turns out to be a Remote Control session: counted from its computer's logs only.
        assert!(!core.forget_cloud_sessions(&["other".into()]).unwrap());
        assert!(core
            .forget_cloud_sessions(&["session_demo".into()])
            .unwrap());
        assert_eq!(total(&core), 0);
        let sessions = core.call("sessions", json!({ "filters": {} })).unwrap();
        assert!(!sessions.to_string().contains("session_demo"));
    }

    #[test]
    fn ccusage_and_tokscale_files_round_trip_through_the_api() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::with_home(dir.path(), crate::env::Os::Linux);
        let core = Core::open(&dir.path().join("t.db"), env).unwrap();
        let fixtures =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/interop");
        let text = std::fs::read_to_string(fixtures.join("ccusage-daily.json")).unwrap();
        let pre = core
            .call(
                "interop_preview",
                json!({ "text": text, "name": "daily.json" }),
            )
            .unwrap();
        assert_eq!(pre["name"], "daily.json");
        assert_eq!(pre["preview"]["needsTool"], true);
        let file_tokens = pre["preview"]["fileTokens"].as_i64().unwrap();
        assert_eq!(
            pre["preview"]["added"]["tokens"].as_i64().unwrap(),
            file_tokens
        );
        let done = core
            .call(
                "interop_import",
                json!({ "path": fixtures.join("ccusage-daily.json").to_string_lossy() }),
            )
            .unwrap();
        assert_eq!(done["added"]["tokens"].as_i64().unwrap(), file_tokens);
        let ov = core.call("overview", json!({ "filters": {} })).unwrap();
        assert_eq!(
            ov["allTime"]["tokens"]["total"].as_i64().unwrap(),
            file_tokens
        );
        let batches = core.call("interop_batches", json!({})).unwrap();
        assert_eq!(batches[0]["fileName"], "ccusage-daily.json");
        assert_eq!(batches[0]["origin"], "ccusage");

        let out = dir.path().join("graph.json");
        let e = core
            .call(
                "interop_export",
                json!({ "exportFormat": "tokscale_graph", "path": out.to_string_lossy() }),
            )
            .unwrap();
        assert_eq!(e["name"], "tokscale-graph.json");
        assert!(std::fs::read_to_string(&out)
            .unwrap()
            .contains("\"contributions\""));
        let e = core
            .call("interop_export", json!({ "exportFormat": "ccusage_daily" }))
            .unwrap();
        assert!(e["text"].as_str().unwrap().contains("\"daily\""));

        // Prices from a Tokscale pricing file become overrides.
        let pricing = std::fs::read_to_string(fixtures.join("tokscale-pricing.json")).unwrap();
        let p = core
            .call("interop_import", json!({ "text": pricing }))
            .unwrap();
        assert_eq!(p["prices"], 3);
        let overrides = core.call("price_overrides", json!({})).unwrap();
        assert!(overrides.to_string().contains("demo-local-model"));

        let id = batches[0]["id"].as_i64().unwrap();
        core.call("interop_delete", json!({ "id": id })).unwrap();
        let ov = core.call("overview", json!({ "filters": {} })).unwrap();
        assert_eq!(ov["allTime"]["tokens"]["total"].as_i64().unwrap(), 0);
    }
    #[test]
    fn mcp_install_round_trip_through_the_api() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::with_home(dir.path(), crate::env::Os::Linux);
        let core = Core::open(&dir.path().join("data").join("t.db"), env).unwrap();
        let st = core.call("mcp_status", Value::Null).unwrap();
        assert_eq!(st["available"], false);
        assert!(st["command"]
            .as_str()
            .unwrap()
            .starts_with("claude mcp add --scope user myaistats -- "));
        // Without the sidecar nothing can be installed.
        assert!(core.call("mcp_plan", Value::Null).is_err());
        core.set_mcp_exe(dir.path().join("bin").join("myaistats-mcp"));
        let cfg = dir.path().join(".claude.json");
        std::fs::write(&cfg, "{\n  \"numStartups\": 3\n}\n").unwrap();
        let plan = core.call("mcp_plan", Value::Null).unwrap();
        assert_eq!(plan["path"], cfg.to_string_lossy().as_ref());
        // Only the offered files.
        let mut other = plan.clone();
        other["path"] = dir.path().join("elsewhere.json").to_string_lossy().into();
        assert!(core
            .call("mcp_install", json!({ "mcpPlan": other }))
            .is_err());
        core.call("mcp_install", json!({ "mcpPlan": plan }))
            .unwrap();
        let st = core.call("mcp_status", Value::Null).unwrap();
        assert_eq!(st["targets"][0]["installed"], true);
        assert_eq!(st["targets"][0]["hasBackup"], true);
        let out = core.call("mcp_uninstall", Value::Null).unwrap();
        assert_eq!(out, "restored");
        assert_eq!(
            std::fs::read_to_string(&cfg).unwrap(),
            "{\n  \"numStartups\": 3\n}\n"
        );
    }
    #[cfg(feature = "plugins")]
    #[test]
    fn plugins_round_trip_through_the_api() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        let env = Env::with_home(dir.path(), crate::env::Os::Linux);
        let core = Core::open(&dir.path().join("data").join("t.db"), env).unwrap();
        let logs = dir.path().join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::copy(crate::plugins::tests::fixture(), logs.join("usage.jsonl")).unwrap();
        // No plugins folder: nothing listed, scanning works.
        assert_eq!(core.call("plugins", Value::Null).unwrap(), json!([]));
        core.call("scan", Value::Null).unwrap();

        let b64 = base64::engine::general_purpose::STANDARD
            .encode(crate::plugins::tests::wasm("example_jsonl"));
        let added = core
            .call("plugin_add", json!({ "wasmBase64": b64 }))
            .unwrap();
        assert_eq!(added["id"], "jsonl-usage");
        let p = json!({ "plugin": "jsonl-usage" });
        core.call(
            "plugin_add_folder",
            json!({ "plugin": "jsonl-usage", "path": logs.to_string_lossy() }),
        )
        .unwrap();
        // Disabled until enabled: the scan reads nothing.
        core.call("scan", Value::Null).unwrap();
        assert_eq!(core.call("plugins", Value::Null).unwrap()[0]["events"], 0);
        core.call(
            "plugin_set_enabled",
            json!({ "plugin": "jsonl-usage", "enabled": true }),
        )
        .unwrap();
        core.call("scan", Value::Null).unwrap();
        let list = core.call("plugins", Value::Null).unwrap();
        assert_eq!(list[0]["enabled"], true);
        assert_eq!(list[0]["events"], 6);
        assert!(core.watch_roots().contains(&logs));
        let ov = core
            .call(
                "overview",
                json!({ "filters": { "sources": ["plugin:jsonl-usage"] } }),
            )
            .unwrap();
        assert!(ov["allTime"]["tokens"]["total"].as_i64().unwrap() > 0);
        core.call("plugin_remove", p).unwrap();
        assert_eq!(core.call("plugins", Value::Null).unwrap(), json!([]));
    }
}
