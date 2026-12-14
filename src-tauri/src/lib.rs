//! Tauri shell. All data logic lives in `myaistats-core`; the UI talks to it through the single
//! `api` command plus a few events.

use std::sync::Arc;

use myaistats_core::api::Core;
use myaistats_core::env::Env;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

/// Events sent to the UI.
const EV_SCAN_PROGRESS: &str = "scan-progress";
const EV_SCAN_DONE: &str = "scan-done";
const EV_DATA_CHANGED: &str = "data-changed";

/// Run a full scan on a worker thread, streaming progress to the UI.
fn spawn_scan(app: AppHandle, core: Arc<Core>) {
    std::thread::spawn(move || {
        let progress_app = app.clone();
        let progress = move |p: myaistats_core::scanner::Progress| {
            let _ = progress_app.emit(EV_SCAN_PROGRESS, p);
        };
        match core.scan(&progress) {
            Ok(report) => {
                let _ = app.emit(EV_SCAN_DONE, &report);
                let _ = app.emit(EV_DATA_CHANGED, ());
            }
            Err(e) => {
                tracing::warn!("scan failed: {e:#}");
                let _ = app.emit(
                    EV_SCAN_DONE,
                    serde_json::json!({ "error": format!("{e:#}") }),
                );
            }
        }
    });
}

#[tauri::command]
async fn api(
    app: AppHandle,
    core: State<'_, Arc<Core>>,
    cmd: String,
    args: Option<Value>,
) -> Result<Value, String> {
    let core = core.inner().clone();
    if cmd == "scan" {
        if core.is_scanning() {
            return Err("a scan is already running".into());
        }
        spawn_scan(app, core);
        return Ok(Value::Null);
    }
    let changes_data = matches!(
        cmd.as_str(),
        "settings_set"
            | "import_file"
            | "price_override_set"
            | "price_override_delete"
            | "source_forget"
            | "prices_refresh"
    );
    let result =
        tauri::async_runtime::spawn_blocking(move || core.call(&cmd, args.unwrap_or(Value::Null)))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("{e:#}"));
    if changes_data && result.is_ok() {
        let _ = app.emit(EV_DATA_CHANGED, ());
    }
    result
}

/// Write an export (PNG/CSV) to a path the user picked in the native save dialog.
#[tauri::command]
async fn save_bytes(path: String, bytes: Vec<u8>) -> Result<(), String> {
    std::fs::write(&path, bytes).map_err(|e| e.to_string())
}

fn open_core(app: &AppHandle) -> anyhow::Result<Core> {
    if std::env::var("MYAISTATS_DEMO").is_ok_and(|v| v == "1") {
        // Synthetic data only: nothing on this machine is read.
        let dir = std::env::temp_dir().join("myaistats-demo");
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("demo.db");
        let mut core = Core::open(
            &path,
            Env::with_home(&dir, myaistats_core::env::Os::current()),
        )?;
        let now = chrono::Utc::now().timestamp_millis();
        core.now_override = Some(now);
        let mut db = myaistats_core::db::Db::open(&path)?;
        myaistats_core::demo::generate(
            &mut db,
            250_000,
            400,
            now,
            42,
            &core.bucketer(),
            &core.prices(),
        )?;
        return Ok(core);
    }
    let dir = app.path().app_local_data_dir()?;
    Core::open(&dir.join("myaistats.db"), Env::from_system())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .setup(|app| {
            let handle = app.handle().clone();
            let core = Arc::new(open_core(&handle)?);
            app.manage(core.clone());
            let demo = core.now_override.is_some();
            if !demo {
                // Prices first (the only default network request), then the first scan.
                std::thread::spawn(move || {
                    if let Err(e) = core.refresh_prices(false) {
                        tracing::warn!("price refresh failed: {e:#}");
                    }
                    spawn_scan(handle, core);
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![api, save_bytes])
        .run(tauri::generate_context!())
        .expect("error while running MyAIStats");
}
