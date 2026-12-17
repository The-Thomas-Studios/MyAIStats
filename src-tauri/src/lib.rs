//! Tauri shell. All data logic lives in `myaistats-core`; the UI talks to it through the single
//! `api` command plus a few events.

mod live;

use std::path::PathBuf;
use std::sync::Arc;

use myaistats_core::api::Core;
use myaistats_core::env::{Env, Os};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_autostart::ManagerExt;

/// Events sent to the UI.
const EV_SCAN_PROGRESS: &str = "scan-progress";
const EV_SCAN_DONE: &str = "scan-done";
pub(crate) const EV_DATA_CHANGED: &str = "data-changed";

/// Run a full scan on a worker thread, streaming progress to the UI.
pub(crate) fn spawn_scan(app: AppHandle, core: Arc<Core>) {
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
    let core_for_settings = core.clone();
    if cmd == "scan" {
        if core.is_scanning() {
            return Err("a scan is already running".into());
        }
        spawn_scan(app, core);
        return Ok(Value::Null);
    }
    let is_settings = cmd == "settings_set";
    let changes_data = matches!(
        cmd.as_str(),
        "settings_set"
            | "anomaly_dismiss"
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
    if is_settings && result.is_ok() {
        sync_autostart(&app, &core_for_settings);
    }
    result
}

/// Match the OS login item to the "launch at login" setting (never in portable mode).
fn sync_autostart(app: &AppHandle, core: &Core) {
    if core.portable {
        return;
    }
    let want = core.settings().launch_at_login;
    let auto = app.autolaunch();
    if auto.is_enabled().unwrap_or(false) != want {
        let r = if want { auto.enable() } else { auto.disable() };
        if let Err(e) = r {
            tracing::warn!("autostart: {e}");
        }
    }
}

/// A bundled sidecar (Tauri `externalBin` puts it next to the app binary).
fn sidecar_exe(bin: &str) -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let name = format!("{bin}{}", std::env::consts::EXE_SUFFIX);
    let p = dir.join(name);
    p.exists().then_some(p)
}

/// Write an export (PNG/CSV) to a path the user picked in the native save dialog.
#[tauri::command]
async fn save_bytes(path: String, bytes: Vec<u8>) -> Result<(), String> {
    std::fs::write(&path, bytes).map_err(|e| e.to_string())
}

/// Portable data folder (F24), from the marker, the folder next to the AppImage / app, or
/// `--portable`.
fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let args: Vec<String> = std::env::args().skip(1).collect();
    myaistats_core::portable::data_dir(&exe, appimage.as_deref(), &args, Os::current())
}

fn open_core(app: &AppHandle, portable: Option<&PathBuf>) -> anyhow::Result<Core> {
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
    if let Some(dir) = portable {
        std::fs::create_dir_all(dir)?;
        let mut core = Core::open(&dir.join("myaistats.db"), Env::from_system())?;
        core.portable = true;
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
    let portable = portable_dir();
    if let (Some(dir), true) = (&portable, cfg!(target_os = "linux")) {
        // GTK would keep its settings cache in ~/.cache/dconf and Mesa its shader cache in
        // ~/.cache: keep both off the user's home. Set before any thread starts.
        std::env::set_var("GSETTINGS_BACKEND", "memory");
        std::env::set_var("MESA_SHADER_CACHE_DIR", dir.join("cache"));
    }
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            live::show_main(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init());
    // Both keep state in the user's app data folders / login items: not in portable mode.
    if portable.is_none() {
        builder = builder
            .plugin(tauri_plugin_autostart::init(
                tauri_plugin_autostart::MacosLauncher::LaunchAgent,
                None,
            ))
            .plugin(tauri_plugin_window_state::Builder::default().build());
    }
    builder
        .setup(move |app| {
            let handle = app.handle().clone();
            // The main window is created here so portable mode can keep the webview's own data
            // (WebView2 / WebKit cache and storage) in the portable folder.
            if let Some(cfg) = app.config().app.windows.iter().find(|w| w.label == "main") {
                let mut w = tauri::WebviewWindowBuilder::from_config(&handle, cfg)?;
                if let Some(dir) = &portable {
                    w = w.data_directory(myaistats_core::portable::webview_dir(dir));
                }
                w.build()?;
            }
            let core = Arc::new(open_core(&handle, portable.as_ref())?);
            app.manage(core.clone());
            if let Some(exe) = sidecar_exe("myaistats-statusline") {
                core.set_helper_exe(exe);
            }
            if let Some(exe) = sidecar_exe("myaistats-mcp") {
                core.set_mcp_exe(exe);
            }
            live::create_tray(&handle, &core)?;
            let demo = core.now_override.is_some();
            if demo {
                live::start(handle, core);
            } else {
                // Local model proxies (Ollama, LM Studio), when turned on in Settings.
                core.enable_local_proxies();
                // Phone view server on the local network, when turned on in Settings.
                core.enable_phone_view();
                let live_core = core.clone();
                let live_handle = handle.clone();
                // Prices first (the only default network request), then the first scan.
                std::thread::spawn(move || {
                    if let Err(e) = core.refresh_prices(false) {
                        tracing::warn!("price refresh failed: {e:#}");
                    }
                    spawn_scan(handle, core);
                    live::start(live_handle, live_core);
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let close_to_tray = window
                    .app_handle()
                    .try_state::<Arc<Core>>()
                    .is_some_and(|c| c.settings().close_to_tray);
                if close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![api, save_bytes])
        .run(tauri::generate_context!())
        .expect("error while running MyAIStats");
}
