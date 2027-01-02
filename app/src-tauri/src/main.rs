//! Grace's desktop app: one window showing the UI, with Grace's local API
//! running in-process on 127.0.0.1 (spec §7.2). The window learns the API's
//! address and token through the `api_info` command.
//!
//! Live mode: Grace lives in the tray. It watches Claude Code's session
//! folder, re-reads what changed, re-checks rules, and notifies once per
//! pinned rule lost (M1) and once for the rules a check finds broken (M2).
//! The tray's status line names the latest problem, or else says where you
//! left off (M3). Closing the window destroys the web view (it's most of the
//! memory) while Grace keeps watching; Open Grace builds it again.
//!
//! The app carries Grace's CLI next to its own program (Tauri's sidecar).
//! Fixes and blocks copy it to `~/.grace/bin`, where Grace's hooks run it,
//! and each start brings that copy up to date after an update.
//!
//! Only one Grace runs at a time: opening her again while she's in the tray
//! brings her window back instead of starting a second copy.

// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod notices;
#[cfg(windows)]
mod web_view;

use grace_core::api::{self, ApiOptions, Beside};
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::store::Store;
use grace_core::{
    incidents, live, memory_watch, pages, panics, paths, resume, safe_stop, saved_tests, scan,
    sidecar, timefmt, window_theme,
};
use notices::notify;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::WebviewUrl;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::window::Color;
use tauri::{AppHandle, Manager, RunEvent, Theme, WebviewWindow, WebviewWindowBuilder, Wry};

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
const FAILED: &str = "Grace couldn't check your sessions";
/// How often the status line is written again: "2 hours ago" goes out of date
/// by itself. A check that failed is tried again as often.
const STATUS_EVERY: Duration = Duration::from_secs(60);
/// Changed sessions are checked once the AIs have been quiet for this long.
const QUIET: Duration = Duration::from_secs(2);
/// At the latest this long after the first change: AIs that work side by side
/// may not pause for hours.
const LONGEST: Duration = Duration::from_secs(30);

/// The tray's status line (DESIGN §3): the latest problem, else where you left
/// off, else what Grace is doing.
#[derive(Clone)]
struct Status {
    item: MenuItem<Wry>,
    paused: Arc<AtomicBool>,
    /// Whether the last check failed. Until one works, the rest of what the
    /// line could say may be out of date.
    failed: Arc<AtomicBool>,
    /// Whether she can't watch some of the sessions. Counts as a failed check:
    /// she only hears about them when she looks by herself.
    unwatched: Arc<AtomicBool>,
    /// The latest pinned rule a check found lost. Lost rules are reported once,
    /// so the line keeps naming it until a broken rule is open.
    lost: Arc<Mutex<Option<String>>>,
    /// How far looking for a moment is (spec §8.9). It costs money, so it
    /// comes before the rest, also while Grace is paused.
    looking: Arc<Mutex<Option<String>>>,
    /// What the line says now.
    shown: Arc<Mutex<String>>,
}

impl Status {
    /// Writes the line on the main thread, which owns the menu. Each update
    /// waits its turn there, so a check that ends just after a click on Pause
    /// can't write over "Grace is paused".
    fn show(&self, latest: Latest) {
        let status = self.clone();
        let app = self.item.app_handle();
        if let Err(err) = app.run_on_main_thread(move || status.write(latest)) {
            eprintln!("Grace couldn't update her tray: {err}");
        }
    }

    fn has_failed(&self) -> bool {
        self.failed.load(Ordering::SeqCst) || self.unwatched.load(Ordering::SeqCst)
    }

    /// While she looks for a moment, says how far she is. Otherwise names the
    /// latest open problem, else the latest lost rule, else where you last
    /// worked, else says Grace is watching; while paused or after a failed
    /// check, says so. Only on the main thread: from another one,
    /// `set_text` would wait for it with `shown` locked.
    fn write(&self, latest: Latest) {
        let looking = self.looking.lock().ok().and_then(|line| line.clone());
        let text = if let Some(looking) = looking {
            looking
        } else if self.paused.load(Ordering::SeqCst) {
            PAUSED.to_string()
        } else if self.has_failed() {
            FAILED.to_string()
        } else {
            latest
                .problem
                .or_else(|| self.lost.lock().ok().and_then(|lost| lost.clone()))
                .or(latest.worked)
                .unwrap_or_else(|| WATCHING.to_string())
        };
        let Ok(mut shown) = self.shown.lock() else {
            return;
        };
        if *shown != text {
            eprintln!("Grace's tray says: {text}");
            // A menu reads "&" as the mark of a shortcut key, and "&&" as "&".
            let _ = self.item.set_text(text.replace('&', "&&"));
            *shown = text;
        }
    }
}

/// What Grace's database gives the status line.
#[derive(Default)]
struct Latest {
    /// The latest open incident.
    problem: Option<String>,
    /// Where the person last worked.
    worked: Option<String>,
}

impl Latest {
    fn read(store: &Store) -> anyhow::Result<Latest> {
        Ok(Latest {
            problem: incidents::status_line(store)?,
            worked: resume::last_worked(store, timefmt::now_ms())?,
        })
    }
}

/// Where the sessions of the tools that are switched on are.
fn session_folders(discovery: &DiscoveryEnv) -> anyhow::Result<Vec<PathBuf>> {
    let config = Config::load(&discovery.grace_home)?;
    Ok(scan::folders_for(&config, discovery))
}

/// Watches those folders, as they are now: a tool can be switched on or off, or
/// used for the first time, while Grace runs.
fn follow_sessions(watcher: &mut live::Watcher, discovery: &DiscoveryEnv, status: &Status) {
    let followed = session_folders(discovery).and_then(|folders| watcher.follow(&folders));
    status.unwatched.store(followed.is_err(), Ordering::SeqCst);
    if let Err(err) = followed {
        eprintln!("Grace can't watch for new sessions: {err:#}");
    }
}

/// The page background (`--paper` in `ui/src/styles.css`), painted behind the
/// page so the window isn't blank white while the web view starts.
/// `ui/src/window-colours.test.ts` checks these match the UI.
const PAPER_LIGHT: Color = Color(0xf7, 0xf1, 0xeb, 0xff);
const PAPER_DARK: Color = Color(0x1f, 0x1d, 0x1b, 0xff);

fn paper(dark: bool) -> Color {
    if dark { PAPER_DARK } else { PAPER_LIGHT }
}

/// The page says which theme it shows. The window behind it takes the same
/// colour, and the next window starts in it.
#[tauri::command]
fn page_theme(window: WebviewWindow, dark: bool) {
    let _ = window.set_background_color(Some(paper(dark)));
    if let Err(err) = window_theme::remember(&paths::grace_home(), dark) {
        eprintln!("Grace couldn't remember the window's theme: {err:#}");
    }
}

/// Shows the window, building it again if it was closed. It's painted in the
/// theme it last had from its first frame. Nothing says which theme that is
/// before the very first window, so that one stays hidden until it's built.
/// Soon after a notification, it opens at the page that was about. If it can't
/// be made, another one says so: else a click on Grace would do nothing.
fn open_window(app: &AppHandle) {
    let page = app.state::<notices::Last>().take();
    if let Some(window) = app.get_webview_window("main") {
        if let Some(page) = page {
            let _ = window.eval(notices::script(&page));
        }
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    let Some(mut config) = app.config().app.windows.first().cloned() else {
        return;
    };
    if let Some(page) = &page {
        config.url = WebviewUrl::App(format!("index.html{}", notices::hash(page)).into());
    }
    let dark = window_theme::was_dark(&paths::grace_home());
    let window = WebviewWindowBuilder::from_config(app, &config).and_then(|builder| {
        // If this fails there's no window, as when wry can't make its own:
        // Grace never opens one that could send crash reports.
        #[cfg(windows)]
        let builder = {
            let data_folder = app.path().app_local_data_dir()?;
            builder
                .with_environment(web_view::environment(&data_folder).map_err(anyhow::Error::from)?)
        };
        match dark {
            Some(dark) => builder.background_color(paper(dark)),
            None => builder.visible(false),
        }
        .build()
    });
    match window {
        Ok(window) => {
            if dark.is_none() {
                let dark = matches!(window.theme(), Ok(Theme::Dark));
                let _ = window.set_background_color(Some(paper(dark)));
                let _ = window.show();
            }
            let _ = window.set_focus();
        }
        Err(err) => {
            eprintln!("Grace couldn't open her window: {err}");
            let no_web_view = cfg!(windows) && tauri::webview_version().is_err();
            let (title, body) = notices::no_window(&err.to_string(), no_web_view);
            notify(app, title, body, page.unwrap_or_else(|| "/".to_string()));
        }
    }
}

/// Reads new session data, re-checks rules and looks for broken ones. Notifies
/// once per lost pinned rule, once per hand-off that lost rules, and once for
/// all the rules found broken, even when a later step fails. The tray says
/// when a check failed; a crash counts as one, and the next change is checked
/// again.
fn check_and_notify(app: &AppHandle, discovery: &DiscoveryEnv, status: &Status) {
    let mut found = live::Found::default();
    let latest = panics::caught(|| {
        let config = Config::load(&discovery.grace_home)?;
        let mut store = Store::open(&discovery.grace_home.join("grace.db"))?;
        live::check(&mut store, &config, discovery, &mut found)?;
        Latest::read(&store)
    });
    for alert in &found.alerts {
        notify(app, alert.title(), alert.body(), alert.page.clone());
    }
    if let Some((title, body)) = incidents::notification(&found.incidents) {
        notify(app, title, body, pages::problems(&found.incidents));
    }
    if let Some((title, body)) = memory_watch::notification(&found.memories) {
        notify(app, title, body, memory_watch::page(&found.memories));
    }
    if let Some((title, body)) = saved_tests::notification(&found.tests) {
        notify(app, title, body, saved_tests::page(&found.tests));
    }
    let projects = Store::open(&discovery.grace_home.join("grace.db"))
        .and_then(|store| store.list_projects())
        .unwrap_or_default();
    match safe_stop::untold(&discovery.grace_home, &projects) {
        Ok(asked) => asked
            .into_iter()
            .for_each(|notice| notify(app, notice.title, notice.body, notice.page)),
        Err(err) => eprintln!("Grace couldn't look for an AI's request: {err:#}"),
    }
    if let Some(alert) = found.alerts.last()
        && let Ok(mut lost) = status.lost.lock()
    {
        *lost = Some(format!("{} in {}", alert.title(), alert.project));
    }
    status.failed.store(latest.is_err(), Ordering::SeqCst);
    status.show(latest.unwrap_or_else(|err| {
        eprintln!("Grace couldn't check your sessions: {err:#}");
        Latest::default()
    }));
}

fn main() {
    tauri::Builder::default()
        // First, so a second start hands over before doing anything else. The
        // second copy waits for this to return, and Grace may still be building
        // her first window, so the event loop opens the window afterwards. From
        // this thread it would run at once, hence the other one.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let app = app.clone();
            std::thread::spawn(move || {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || open_window(&handle));
            });
        }))
        .plugin(tauri_plugin_notification::init())
        // Before anything can notify.
        .manage(notices::Last::default())
        .setup(|app| {
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
            listener.set_nonblocking(true)?;
            let port = listener.local_addr()?.port();
            let token = api::random_token();
            let discovery = DiscoveryEnv::from_system();
            let cli = std::env::current_exe()
                .ok()
                .and_then(|exe| sidecar::bundled(&exe));
            let options = ApiOptions {
                keys: grace_core::keys::here(),
                grace_home: discovery.grace_home.clone(),
                token: token.clone(),
                allowed_origins: WINDOW_ORIGINS.iter().map(|o| o.to_string()).collect(),
                discovery: discovery.clone(),
                ui: None,
                cli: cli.clone(),
            };
            let paused = Arc::new(AtomicBool::new(false));
            let status = Status {
                item: MenuItem::with_id(app, "status", WATCHING, false, None::<&str>)?,
                paused: paused.clone(),
                failed: Arc::default(),
                unwatched: Arc::default(),
                lost: Arc::default(),
                looking: Arc::default(),
                shown: Arc::new(Mutex::new(WATCHING.to_string())),
            };
            // The Ollama proxy, the browser extension's own address, and how
            // looking for a moment goes.
            let (teller, ended) = (app.handle().clone(), app.handle().clone());
            let (line, db) = (status.clone(), discovery.grace_home.join("grace.db"));
            let beside = Beside {
                tell: Arc::new(move |notice| {
                    notify(&teller, notice.title, notice.body, notice.page)
                }),
                looking: Arc::new(move |looking| {
                    if let Ok(mut now) = line.looking.lock() {
                        *now = looking;
                    }
                    let latest = Store::open(&db).and_then(|store| Latest::read(&store));
                    line.show(latest.unwrap_or_default());
                }),
                ended: Arc::new(move |notice| {
                    // In front, the page shows it already.
                    let window = ended.get_webview_window("main");
                    if !window.is_some_and(|window| window.is_focused().unwrap_or(false)) {
                        notify(&ended, notice.title, notice.body, notice.page);
                    }
                }),
                ..Beside::default()
            };
            tauri::async_runtime::spawn(async move {
                match tokio::net::TcpListener::from_std(listener) {
                    Ok(listener) => {
                        let router = api::router_with(options, beside);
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
            // As soon as the page can ask for the API's address.
            open_window(app.handle());

            // The tray (DESIGN §3): a status line, Open Grace, Pause Grace, Quit.
            let open = MenuItem::with_id(app, "open", "Open Grace", true, None::<&str>)?;
            let pause =
                CheckMenuItem::with_id(app, "pause", "Pause Grace", true, false, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Grace", true, None::<&str>)?;
            let separator = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&status.item, &separator, &open, &pause, &quit])?;
            let menu_status = status.clone();
            let menu_discovery = discovery.clone();
            let mut tray = TrayIconBuilder::with_id("grace")
                .tooltip("Grace")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "open" => open_window(app),
                    "pause" => {
                        let now_paused = !menu_status.paused.load(Ordering::SeqCst);
                        menu_status.paused.store(now_paused, Ordering::SeqCst);
                        menu_status.show(Latest::default());
                        if !now_paused {
                            // Catch up on what changed while paused.
                            let (app, discovery) = (app.clone(), menu_discovery.clone());
                            let status = menu_status.clone();
                            std::thread::spawn(move || check_and_notify(&app, &discovery, &status));
                        }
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
            let handle = app.handle().clone();
            let watch_status = status.clone();
            let watch_discovery = discovery.clone();
            let mut watcher = live::watch(QUIET, LONGEST, move || {
                if !paused.load(Ordering::SeqCst) {
                    check_and_notify(&handle, &watch_discovery, &watch_status);
                }
            })?;
            follow_sessions(&mut watcher, &discovery, &status);
            let (line, db) = (status.clone(), discovery.grace_home.join("grace.db"));
            let (retry_handle, retry_discovery) = (app.handle().clone(), discovery.clone());
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(STATUS_EVERY);
                    let failed = line.has_failed();
                    follow_sessions(&mut watcher, &retry_discovery, &line);
                    if line.paused.load(Ordering::SeqCst) {
                        continue;
                    }
                    // Hours can pass before a session changes, and what went
                    // wrong may be over by now. Once she can watch again, a
                    // last look finds what she wasn't told about.
                    if failed || line.has_failed() {
                        check_and_notify(&retry_handle, &retry_discovery, &line);
                        continue;
                    }
                    match Store::open(&db).and_then(|store| Latest::read(&store)) {
                        Ok(latest) => line.show(latest),
                        Err(err) => eprintln!("Grace couldn't update her tray: {err:#}"),
                    }
                }
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                // After an update, bring the copy Grace's hooks run up to date.
                if let Some(cli) = &cli
                    && let Err(err) = sidecar::refresh(cli, &discovery.grace_home)
                {
                    eprintln!("Grace couldn't update its CLI for the hooks: {err:#}");
                }
                check_and_notify(&handle, &discovery, &status);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![api_info, page_theme])
        .build(tauri::generate_context!())
        .expect("Grace couldn't start")
        .run(|app, event| {
            // Closing the last window keeps Grace in the tray; Quit really quits.
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = &event
            {
                api.prevent_exit();
            }
            // A Mac doesn't start a second copy when Grace is opened again, from
            // the Dock or Finder. It tells the one that runs.
            #[cfg(target_os = "macos")]
            if let RunEvent::Reopen { .. } = event {
                open_window(app);
            }
            // Windows asked her to end, because it shuts down or an installer
            // updates or removes her. Tauri then leaves ending the process to
            // Windows, which gives it half a minute while the installer waits.
            if cfg!(windows) && matches!(event, RunEvent::Exit) {
                app.cleanup_before_exit();
                std::process::exit(0);
            }
        });
}
