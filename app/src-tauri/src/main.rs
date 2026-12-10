//! Grace's desktop app: one window showing the UI, with Grace's local API
//! running in-process on 127.0.0.1 (spec §7.2). The window learns the API's
//! address and token through the `api_info` command.
//!
//! Live mode (M1): Grace lives in the tray. It watches Claude Code's session
//! folder, re-reads what changed, re-checks rules, and sends one notification
//! when a pinned rule is lost. Closing the window destroys the web view (it's
//! most of the memory) while Grace keeps watching; Open Grace builds it again.

// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use grace_core::api::{self, ApiOptions};
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::store::Store;
use grace_core::{Redactor, live, scan};
use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WebviewWindowBuilder, Wry};
use tauri_plugin_notification::NotificationExt;

#[derive(Clone, Serialize)]
struct ApiInfo {
    base_url: String,
    token: String,
}

#[tauri::command]
fn api_info(info: tauri::State<'_, ApiInfo>) -> ApiInfo {
    info.inner().clone()
}

/// The page origins the desktop window can have (Windows, macOS/Linux, `tauri dev`).
const WINDOW_ORIGINS: [&str; 4] = [
    "http://tauri.localhost",
    "https://tauri.localhost",
    "tauri://localhost",
    "http://localhost:5173",
];

const WATCHING: &str = "Grace is watching your sessions";
const PAUSED: &str = "Grace is paused";

/// Keeps the watcher alive for as long as the app runs.
struct Live {
    _watcher: Option<live::Watcher>,
}

/// Shows the window, building it again if it was closed.
fn open_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    let Some(config) = app.config().app.windows.first() else {
        return;
    };
    match WebviewWindowBuilder::from_config(app, config).and_then(|builder| builder.build()) {
        Ok(window) => {
            let _ = window.set_focus();
        }
        Err(err) => eprintln!("Grace couldn't open its window: {err}"),
    }
}

/// Reads new session data, re-checks rules and notifies once per lost pinned rule.
fn check_and_notify(app: &AppHandle, discovery: &DiscoveryEnv, status: &MenuItem<Wry>) {
    let result = (|| -> anyhow::Result<Vec<live::Alert>> {
        let config = Config::load(&discovery.grace_home)?;
        let mut store = Store::open(&discovery.grace_home.join("grace.db"))?;
        let adapters = scan::adapters_for(&config, discovery);
        scan::scan(
            &mut store,
            &adapters,
            &Redactor::new(config.redact_emails),
            &mut |_| {},
        )?;
        live::new_alerts(&store)
    })();
    match result {
        Ok(alerts) => {
            for alert in &alerts {
                let _ = app
                    .notification()
                    .builder()
                    .title(alert.title())
                    .body(alert.body())
                    .show();
            }
            if let Some(latest) = alerts.last() {
                let _ = status.set_text(format!("{} in {}", latest.title(), latest.project));
            }
        }
        Err(err) => eprintln!("Grace couldn't check your sessions: {err:#}"),
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
            listener.set_nonblocking(true)?;
            let port = listener.local_addr()?.port();
            let token = api::random_token();
            let discovery = DiscoveryEnv::from_system();
            let options = ApiOptions {
                grace_home: discovery.grace_home.clone(),
                token: token.clone(),
                allowed_origins: WINDOW_ORIGINS.iter().map(|o| o.to_string()).collect(),
                discovery: discovery.clone(),
                ui: None,
                // The CLI comes on board in M2 Task 13; until then, fixes and
                // blocks use the copy already in Grace's folder.
                cli: None,
            };
            tauri::async_runtime::spawn(async move {
                match tokio::net::TcpListener::from_std(listener) {
                    Ok(listener) => {
                        let router = api::router(options);
                        if let Err(err) = api::run(listener, router, std::future::pending()).await {
                            eprintln!("Grace's engine stopped: {err}");
                        }
                    }
                    Err(err) => eprintln!("Grace's engine couldn't start: {err}"),
                }
            });
            app.manage(ApiInfo {
                base_url: format!("http://127.0.0.1:{port}"),
                token,
            });

            // The tray (DESIGN §3): a status line, Open Grace, Pause Grace, Quit.
            let paused = Arc::new(AtomicBool::new(false));
            let status = MenuItem::with_id(app, "status", WATCHING, false, None::<&str>)?;
            let open = MenuItem::with_id(app, "open", "Open Grace", true, None::<&str>)?;
            let pause =
                CheckMenuItem::with_id(app, "pause", "Pause Grace", true, false, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Grace", true, None::<&str>)?;
            let separator = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&status, &separator, &open, &pause, &quit])?;
            let menu_status = status.clone();
            let menu_paused = paused.clone();
            let mut tray = TrayIconBuilder::with_id("grace")
                .tooltip("Grace")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "open" => open_window(app),
                    "pause" => {
                        let now_paused = !menu_paused.load(Ordering::SeqCst);
                        menu_paused.store(now_paused, Ordering::SeqCst);
                        let _ = menu_status.set_text(if now_paused { PAUSED } else { WATCHING });
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        open_window(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            // Live checks: once at start, then whenever session files change.
            let folders = vec![discovery.claude_home.join("projects")];
            let handle = app.handle().clone();
            let watch_status = status.clone();
            let watch_discovery = discovery.clone();
            let watcher = live::watch(&folders, Duration::from_secs(2), move || {
                if !paused.load(Ordering::SeqCst) {
                    check_and_notify(&handle, &watch_discovery, &watch_status);
                }
            });
            let watcher = match watcher {
                Ok(watcher) => Some(watcher),
                Err(err) => {
                    eprintln!("Grace can't watch for new sessions: {err:#}");
                    None
                }
            };
            app.manage(Live { _watcher: watcher });
            let handle = app.handle().clone();
            std::thread::spawn(move || check_and_notify(&handle, &discovery, &status));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![api_info])
        .build(tauri::generate_context!())
        .expect("Grace couldn't start")
        .run(|_app, event| {
            // Closing the last window keeps Grace in the tray; Quit really quits.
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
            }
        });
}
