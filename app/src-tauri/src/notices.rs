//! Notifications that lead to what they're about.
//!
//! Tauri's plugin shows notifications on a computer, but doesn't say when one
//! is clicked. So Grace shows them herself, and a click opens the right page.
//! Where that fails, on Windows and macOS, the plugin shows them. And on all
//! three: when Grace is opened soon after a notification, which says
//! "Open Grace", she opens at the page it was about.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
#[cfg(windows)]
use tauri_plugin_notification::NotificationExt;

/// How long after a notification opening Grace still means "show me that".
const SOON: Duration = Duration::from_secs(5 * 60);

/// The page of the last notification, until the window has shown it.
#[derive(Default)]
pub struct Last(Mutex<Option<(String, Instant)>>);

impl Last {
    fn set(&self, page: String) {
        if let Ok(mut last) = self.0.lock() {
            *last = Some((page, Instant::now()));
        }
    }

    /// Once: after that, opening Grace leaves her where she was.
    pub fn take(&self) -> Option<String> {
        let (page, told) = self.0.lock().ok()?.take()?;
        (told.elapsed() < SOON).then_some(page)
    }
}

/// Shows a notification about one of Grace's pages.
pub fn notify(app: &AppHandle, title: String, body: String, page: String) {
    eprintln!("Grace notified: {title}");
    app.state::<Last>().set(page.clone());
    #[cfg(target_os = "linux")]
    show(app, title, body, page);
    #[cfg(windows)]
    match toast::show(app, &title, &body, page) {
        Ok(true) => return,
        Ok(false) => {}
        Err(err) => eprintln!("Grace couldn't show a notification she can follow: {err}"),
    }
    #[cfg(target_os = "macos")]
    mac::show(app, title, body, page);
    #[cfg(windows)]
    let _ = app.notification().builder().title(title).body(body).show();
}

/// What to say when Grace's window can't be made: why, and the one thing that
/// helps. Her installer adds WebView2, which shows windows on Windows, to a
/// computer that has none.
pub fn no_window(err: &str, no_web_view: bool) -> (String, String) {
    let title = "Grace couldn't open her window".to_string();
    if no_web_view {
        let body = "WebView2, the part of Windows that shows it, is missing. Your data is safe. Install Grace again, which adds it.";
        return (title, body.to_string());
    }
    // WebView2's errors are written for programmers, with the words inside.
    let said = err
        .split_once("message: \"")
        .and_then(|(_, said)| said.split_once('"'))
        .map_or(err, |(said, _)| said);
    let said = said.trim_end_matches('.');
    let body = format!(
        "Your computer said: {said}. Your data is safe. Restart the computer, then open Grace again."
    );
    (title, body)
}

/// Opens Grace at the page of a notification that was clicked.
fn follow(app: &AppHandle, page: String) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        handle.state::<Last>().set(page);
        crate::open_window(&handle);
    });
}

/// What Linux desktops call a click on the notification itself.
#[cfg(target_os = "linux")]
const CLICK: &str = "default";

/// The word also comes when the notification was closed, or its time was up.
#[cfg(target_os = "linux")]
fn is_click(action: &str) -> bool {
    action == CLICK
}

/// As the plugin shows them, with the click that it leaves out. Waiting for
/// one takes a thread, until the notification is gone.
#[cfg(target_os = "linux")]
fn show(app: &AppHandle, title: String, body: String, page: String) {
    let app = app.clone();
    std::thread::spawn(move || {
        let shown = notify_rust::Notification::new()
            .summary(&title)
            .body(&written(&body))
            .auto_icon()
            .action(CLICK, "Open Grace")
            .show();
        match shown {
            Ok(shown) => shown.wait_for_action(|action| {
                if is_click(action) {
                    follow(&app, page);
                }
            }),
            Err(err) => eprintln!("Grace couldn't show a notification: {err}"),
        }
    });
}

/// Most Linux desktops read a notification's words as simple HTML, and they can
/// come from a project's rules or from an AI.
#[cfg(target_os = "linux")]
fn written(body: &str) -> String {
    let plain = notify_rust::get_capabilities()
        .is_ok_and(|can| !can.iter().any(|one| one == "body-markup"));
    if plain {
        return body.to_string();
    }
    escaped(body)
}

#[cfg(any(windows, target_os = "linux"))]
fn escaped(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            // XML has no place for these.
            c if c.is_control() => safe.push(' '),
            c => safe.push(c),
        }
    }
    safe
}

/// What the window runs to go to a page.
pub fn script(page: &str) -> String {
    format!("location.hash = '{}'", hash(page))
}

/// A page's address in the window. Only what Grace's own addresses have in
/// them, as it goes into a script.
pub fn hash(page: &str) -> String {
    let ours = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_');
    format!("#{}", page.chars().filter(ours).collect::<String>())
}

/// macOS's own notifications, with the click that the plugin leaves out.
#[cfg(target_os = "macos")]
mod mac {
    use super::Waits;
    use mac_notification_sys::{Notification, NotificationResponse, set_application};
    use tauri::AppHandle;
    use tauri_plugin_notification::NotificationExt;

    static WAITS: Waits = Waits::new();

    /// On a thread of its own, which sleeps until the notification is clicked
    /// or gone. On the main thread the same call would hold up the app. Nothing
    /// waits for this thread, so quitting just ends it.
    pub fn show(app: &AppHandle, title: String, body: String, page: String) {
        let app = app.clone();
        std::thread::spawn(move || {
            if let Some(_wait) = WAITS.start() {
                // As the plugin does. Only the first time counts.
                let _ = set_application(match tauri::is_dev() {
                    true => "com.apple.Terminal",
                    false => &app.config().identifier,
                });
                let answer = Notification::new()
                    .title(&title)
                    .message(&body)
                    .wait_for_click(true)
                    .send();
                match answer {
                    Ok(NotificationResponse::Click) => return super::follow(&app, page),
                    Ok(_) => return,
                    Err(err) => eprintln!("Grace couldn't show a notification: {err}"),
                }
            }
            let _ = app.notification().builder().title(title).body(body).show();
        });
    }
}

/// How many notifications Grace waits for at once on macOS. Each costs a look
/// twice a second, on the main thread, for as long as it's in Notification
/// Center, which can be days. One more than this is shown without waiting.
#[cfg(any(target_os = "macos", test))]
struct Waits(std::sync::atomic::AtomicUsize);

#[cfg(any(target_os = "macos", test))]
impl Waits {
    const MOST: usize = 3;

    const fn new() -> Waits {
        Waits(std::sync::atomic::AtomicUsize::new(0))
    }

    /// `None` when there are enough. Dropping it makes room for another.
    fn start(&self) -> Option<Wait<'_>> {
        use std::sync::atomic::Ordering::SeqCst;
        let others = self.0.fetch_add(1, SeqCst);
        // Dropped right away when there are enough, which takes it off again.
        let wait = Wait(self);
        (others < Waits::MOST).then_some(wait)
    }
}

#[cfg(any(target_os = "macos", test))]
struct Wait<'a>(&'a Waits);

#[cfg(any(target_os = "macos", test))]
impl Drop for Wait<'_> {
    fn drop(&mut self) {
        self.0.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Windows' own notifications, which say when they're clicked.
#[cfg(windows)]
mod toast {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use tauri::AppHandle;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::core::{HSTRING, Result};

    /// Windows only reports a click while Grace still has the notification.
    static SHOWN: Mutex<VecDeque<ToastNotification>> = Mutex::new(VecDeque::new());
    const KEPT: usize = 20;

    /// False when this copy of Grace isn't installed. Windows then doesn't know
    /// her, and shows nothing in her name.
    pub fn show(app: &AppHandle, title: &str, body: &str, page: String) -> Result<bool> {
        if !installed() {
            return Ok(false);
        }
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml(title, body)))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        let app_handle = app.clone();
        toast.Activated(&TypedEventHandler::new(move |_, _| {
            super::follow(&app_handle, page.clone());
            Ok(())
        }))?;
        let name = HSTRING::from(&app.config().identifier);
        ToastNotificationManager::CreateToastNotifierWithId(&name)?.Show(&toast)?;
        if let Ok(mut shown) = SHOWN.lock() {
            shown.push_back(toast);
            if shown.len() > KEPT {
                shown.pop_front();
            }
        }
        Ok(true)
    }

    /// As Tauri's plugin tells.
    fn installed() -> bool {
        let Ok(exe) = tauri::utils::platform::current_exe() else {
            return false;
        };
        exe.parent().is_some_and(|folder| {
            !folder.ends_with("target/debug") && !folder.ends_with("target/release")
        })
    }

    fn xml(title: &str, body: &str) -> String {
        let (title, body) = (super::escaped(title), super::escaped(body));
        format!(
            r#"<toast><visual><binding template="ToastGeneric"><text>{title}</text><text>{body}</text></binding></visual><audio silent="true"/></toast>"#
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_notification_is_followed_once() {
        let last = Last::default();
        assert_eq!(last.take(), None);
        last.set("/problems/1".into());
        last.set("/sessions/2".into());
        assert_eq!(last.take().as_deref(), Some("/sessions/2"));
        assert_eq!(last.take(), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn closing_a_notification_is_no_click() {
        assert!(is_click("default"));
        // What notify-rust says when it was closed or its time was up.
        assert!(!is_click("__closed"));
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn words_from_a_project_are_no_markup() {
        assert_eq!(
            escaped("<a href=\"https://x\">Open</a> & Vec<T>"),
            "&lt;a href=\"https://x\"&gt;Open&lt;/a&gt; &amp; Vec&lt;T&gt;"
        );
    }

    #[test]
    fn only_so_many_notifications_are_waited_for() {
        let waits = Waits::new();
        let mut waiting: Vec<_> = (0..Waits::MOST).map(|_| waits.start()).collect();
        assert!(waiting.iter().all(Option::is_some));
        assert!(waits.start().is_none());
        waiting.pop();
        assert!(waits.start().is_some(), "one is gone, so there's room");
    }

    #[test]
    fn a_window_that_cannot_open_says_why_and_what_helps() {
        let (title, body) = no_window("Not a directory (os error 20)", false);
        assert_eq!(title, "Grace couldn't open her window");
        assert_eq!(
            body,
            "Your computer said: Not a directory (os error 20). Your data is safe. Restart the computer, then open Grace again."
        );
        let locked = r#"runtime error: failed to create webview: WebView2 error: WindowsError(Error { code: HRESULT(0x80070005), message: "Access is denied." })"#;
        let (_, body) = no_window(locked, false);
        assert!(
            body.starts_with("Your computer said: Access is denied. Your data is safe."),
            "{body}"
        );
        let (_, body) = no_window(locked, true);
        assert!(body.ends_with("Install Grace again, which adds it."));
    }

    #[test]
    fn a_page_cannot_bring_a_script_along() {
        assert_eq!(script("/problems/4"), "location.hash = '#/problems/4'");
        assert_eq!(script("/a';x()//"), "location.hash = '#/ax//'");
    }
}
