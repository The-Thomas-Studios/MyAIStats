//! Live updates: file watcher (debounced) with a polling fallback, the background tick that
//! stores status-line snapshots and estimates, notifications, and the tray.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use myaistats_core::alerts::TrayInfo;
use myaistats_core::api::Core;
use myaistats_core::i18n::t;
use myaistats_core::net::Throttle;
use notify::{EventKind, RecursiveMode, Watcher};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::{spawn_scan, EV_DATA_CHANGED};

/// Sent when limit windows changed (status line or the Anthropic request).
pub const EV_LIMITS_CHANGED: &str = "limits-changed";
/// Sent when the update check found a newer release.
pub const EV_UPDATE: &str = "update-available";
const TRAY_ID: &str = "main";

/// Quiet time before changed files are parsed.
const DEBOUNCE: Duration = Duration::from_secs(2);
/// A burst of writes is parsed at least this often.
const MAX_DELAY: Duration = Duration::from_secs(10);
/// Background tick (snapshots, estimates, notifications, tray).
const TICK: Duration = Duration::from_secs(15);
/// Full incremental scan when the watcher works / when it could not start.
const POLL_WITH_WATCHER: Duration = Duration::from_secs(300);
const POLL_WITHOUT_WATCHER: Duration = Duration::from_secs(60);

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn menu(
    app: &AppHandle,
    lang: &str,
    info: &TrayInfo,
    incognito: bool,
) -> tauri::Result<Menu<tauri::Wry>> {
    let m = Menu::new(app)?;
    m.append(&MenuItem::with_id(
        app,
        "today",
        &info.today,
        false,
        None::<&str>,
    )?)?;
    for (i, line) in info.limits.iter().enumerate() {
        m.append(&MenuItem::with_id(
            app,
            format!("limit-{i}"),
            line,
            false,
            None::<&str>,
        )?)?;
    }
    m.append(&PredefinedMenuItem::separator(app)?)?;
    m.append(&MenuItem::with_id(
        app,
        "open",
        t(lang, "open", &[]),
        true,
        None::<&str>,
    )?)?;
    m.append(&MenuItem::with_id(
        app,
        "rescan",
        t(lang, "rescan", &[]),
        true,
        None::<&str>,
    )?)?;
    m.append(&CheckMenuItem::with_id(
        app,
        "incognito",
        t(lang, "incognito", &[]),
        true,
        incognito,
        None::<&str>,
    )?)?;
    m.append(&MenuItem::with_id(
        app,
        "quit",
        t(lang, "quit", &[]),
        true,
        None::<&str>,
    )?)?;
    Ok(m)
}

pub fn create_tray(app: &AppHandle, core: &Arc<Core>) -> tauri::Result<()> {
    let lang = core.settings().lang().to_string();
    let incognito = core.settings().incognito;
    let info = TrayInfo {
        today: "MyAIStats".into(),
        limits: Vec::new(),
    };
    let scan_core = core.clone();
    let mut b = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("MyAIStats")
        .menu(&menu(app, &lang, &info, incognito)?)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, ev| match ev.id().as_ref() {
            "open" => show_main(app),
            "rescan" => {
                if !scan_core.is_scanning() {
                    spawn_scan(app.clone(), scan_core.clone());
                }
            }
            "incognito" => {
                let mut s = scan_core.settings();
                s.incognito = !s.incognito;
                match scan_core.call("settings_set", serde_json::json!({ "settings": s })) {
                    Ok(_) => {
                        let _ = app.emit(EV_DATA_CHANGED, ());
                    }
                    Err(e) => tracing::warn!("incognito: {e:#}"),
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    b.build(app)?;
    Ok(())
}

struct TrayState {
    last: Option<(String, bool, TrayInfo)>,
}

impl TrayState {
    fn update(&mut self, app: &AppHandle, lang: &str, incognito: bool, info: TrayInfo) {
        if self
            .last
            .as_ref()
            .is_some_and(|(l, g, i)| l == lang && *g == incognito && *i == info)
        {
            return;
        }
        if let Some(tray) = app.tray_by_id(TRAY_ID) {
            let tooltip = std::iter::once(info.today.clone())
                .chain(info.limits.iter().cloned())
                .collect::<Vec<_>>()
                .join("\n");
            let _ = tray.set_tooltip(Some(tooltip));
            if let Ok(m) = menu(app, lang, &info, incognito) {
                let _ = tray.set_menu(Some(m));
            }
        }
        self.last = Some((lang.to_string(), incognito, info));
    }
}

fn tick(
    app: &AppHandle,
    core: &Core,
    tray: &mut TrayState,
    throttle: &mut Throttle,
    cloud: &mut Throttle,
    codex: &mut Throttle,
) {
    let polled = core.poll_claude_limits(throttle).unwrap_or_else(|e| {
        tracing::warn!("claude limits: {e:#}");
        false
    });
    match core.poll_cloud_sessions(cloud) {
        Ok(true) => {
            let _ = app.emit(EV_DATA_CHANGED, ());
        }
        Ok(false) => {}
        Err(e) => tracing::warn!("cloud sessions: {e:#}"),
    }
    match core.poll_codex_tasks(codex) {
        Ok(true) => {
            let _ = app.emit(EV_DATA_CHANGED, ());
        }
        Ok(false) => {}
        Err(e) => tracing::warn!("codex cloud tasks: {e:#}"),
    }
    match core.poll_update(false) {
        Ok(Some(n)) => {
            let _ = app
                .notification()
                .builder()
                .title(&n.title)
                .body(&n.body)
                .show();
            let _ = app.emit(EV_UPDATE, ());
        }
        Ok(None) => {}
        Err(e) => tracing::warn!("update check: {e:#}"),
    }
    match core.tick() {
        Ok(out) => {
            if out.limits_changed || polled {
                let _ = app.emit(EV_LIMITS_CHANGED, ());
            }
            if out.data_changed {
                let _ = app.emit(EV_DATA_CHANGED, ());
            }
            for n in out.notices {
                let _ = app
                    .notification()
                    .builder()
                    .title(&n.title)
                    .body(&n.body)
                    .show();
            }
            let s = core.settings();
            tray.update(app, s.lang(), s.incognito, out.tray);
        }
        Err(e) => tracing::warn!("tick failed: {e:#}"),
    }
}

fn scan_changed(app: &AppHandle, core: &Core, paths: &BTreeSet<PathBuf>) {
    let paths: Vec<PathBuf> = paths.iter().cloned().collect();
    match core.scan_paths(&paths) {
        Ok(Some(r)) if r.events_inserted + r.events_updated + r.limits > 0 => {
            let _ = app.emit(EV_DATA_CHANGED, ());
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("rescan of changed files failed: {e:#}"),
    }
}

/// Start the watcher and the tick loop on a background thread.
pub fn start(app: AppHandle, core: Arc<Core>) {
    std::thread::spawn(move || {
        let (tx, rx) = mpsc::channel::<PathBuf>();
        let data_dir = core.data_dir();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                if matches!(ev.kind, EventKind::Create(_) | EventKind::Modify(_)) {
                    for p in ev.paths {
                        let _ = tx.send(p);
                    }
                }
            }
        });
        let mut watching = false;
        let _watcher = match watcher {
            Ok(mut w) => {
                for root in core.watch_roots() {
                    match w.watch(&root, RecursiveMode::Recursive) {
                        Ok(()) => watching = true,
                        Err(e) => tracing::info!("not watching {}: {e}", root.display()),
                    }
                }
                Some(w)
            }
            Err(e) => {
                tracing::warn!("file watcher unavailable, polling instead: {e}");
                None
            }
        };
        let poll_every = if watching {
            POLL_WITH_WATCHER
        } else {
            POLL_WITHOUT_WATCHER
        };
        let mut tray = TrayState { last: None };
        let mut throttle = Throttle::default();
        let mut cloud = Throttle::default();
        let mut codex = Throttle::default();
        let mut pending: BTreeSet<PathBuf> = BTreeSet::new();
        let mut first_change: Option<Instant> = None;
        let mut last_tick = Instant::now() - TICK;
        let mut last_poll = Instant::now();
        loop {
            let wait = if pending.is_empty() { TICK } else { DEBOUNCE };
            match rx.recv_timeout(wait) {
                Ok(p) => {
                    if !p.starts_with(&data_dir) {
                        pending.insert(p);
                        first_change.get_or_insert_with(Instant::now);
                    }
                    // Keep collecting until the burst is over, but not forever.
                    if first_change.is_some_and(|t| t.elapsed() < MAX_DELAY) {
                        continue;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(TICK);
                }
            }
            if !pending.is_empty() {
                scan_changed(&app, &core, &pending);
                pending.clear();
                first_change = None;
                last_tick = Instant::now() - TICK; // refresh tray and alerts right away
            }
            if last_poll.elapsed() >= poll_every && !core.is_scanning() {
                last_poll = Instant::now();
                match core.scan(&|_| {}) {
                    Ok(r) if r.events_inserted + r.events_updated + r.limits > 0 => {
                        let _ = app.emit(EV_DATA_CHANGED, ());
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!("periodic scan failed: {e:#}"),
                }
            }
            if last_tick.elapsed() >= TICK {
                last_tick = Instant::now();
                tick(
                    &app,
                    &core,
                    &mut tray,
                    &mut throttle,
                    &mut cloud,
                    &mut codex,
                );
            }
        }
    });
}
