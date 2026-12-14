//! One entry point for the UI: `Core::call(cmd, args)`. The Tauri shell exposes it as a single
//! command, and the dev bridge example serves it over localhost HTTP so the UI can run in a
//! plain browser against real or demo data.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ts_rs::TS;

use crate::db::Db;
use crate::env::Env;
use crate::import::{self, Mapping};
use crate::pricing::{fetch, Price, PriceBook};
use crate::query::{
    self, Budget, Calendar, CostMode, Dimension, Filters, Granularity, Metric, SessionQuery,
    Subscription,
};
use crate::scanner::{self, Progress, ScanCtx, ScanReport};
use crate::settings::{self, AppSettings};
use crate::tz::Bucketer;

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
    target: Option<String>,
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
    pub price_models: usize,
    pub prices_fetched_at: Option<i64>,
    pub prices_error: Option<String>,
}

pub struct Core {
    /// Writer connection: scans, imports, settings.
    write: Mutex<Db>,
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
        })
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
        Ok(report)
    }

    /// Re-scan specific files (file watcher). Returns `None` while a full scan runs.
    pub fn scan_paths(&self, paths: &[PathBuf]) -> Result<Option<ScanReport>> {
        if self.scanning.swap(true, Ordering::SeqCst) {
            return Ok(None);
        }
        let never = AtomicBool::new(false);
        let result = self.run_scan(Some(paths), &never, &|_| {});
        self.scanning.store(false, Ordering::SeqCst);
        result.map(Some)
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
        match paths {
            Some(p) => scanner::scan_paths(&mut db, &roots, p, &ctx),
            None => scanner::scan(&mut db, &roots, &ctx),
        }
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

    fn with_read<T>(&self, f: impl FnOnce(&Db) -> Result<T>) -> Result<T> {
        let db = self.read.lock().unwrap();
        f(&db)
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
            price_models: self.prices().len(),
            prices_fetched_at: fetched_at,
            prices_error: err,
        })
    }

    /// Run one UI command. Long-running ones (`scan`) block; the Tauri shell runs them on a
    /// worker thread and reports progress through events.
    pub fn call(&self, cmd: &str, args: Value) -> Result<Value> {
        let a: Args = if args.is_null() {
            Args::default()
        } else {
            serde_json::from_value(args).context("bad arguments")?
        };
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
                let prices = self.prices();
                self.with_read(|db| to_value(query::what_if(&db.conn, f, &prices, &target)?))
            }
            "unpriced" => self.with_read(|db| to_value(query::unpriced(&db.conn)?)),
            "time_patterns" => {
                self.with_read(|db| to_value(query::time_patterns(&db.conn, f, mode, a.year, cal)?))
            }
            "projects" => self.with_read(|db| to_value(query::projects(&db.conn, f, mode, cal)?)),
            "sessions" => {
                let q = a.query.unwrap_or_default();
                self.with_read(|db| to_value(query::sessions(&db.conn, f, mode, &q)?))
            }
            "session_detail" => {
                let (src, id) = (need(a.source, "source")?, need(a.session_id, "sessionId")?);
                self.with_read(|db| to_value(query::session_detail(&db.conn, &src, &id, mode)?))
            }
            // ---------------------------------------------------------------- limits & money
            "limits" => self.with_read(|db| to_value(query::limits(&db.conn, self.now())?)),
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
                    "value": query::subscription_value(&db.conn, f, cal.today)?,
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
                {
                    let mut db = self.write.lock().unwrap();
                    new.save(&db)?;
                    let stored = AppSettings::load(&db);
                    *self.settings.write().unwrap() = stored;
                    if tz_changed {
                        db.rebucket_all(&self.bucketer())?;
                    }
                }
                if download_turned_on {
                    let _ = self.refresh_prices(false);
                }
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
            _ => bail!("unknown command: {cmd}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
