//! Notifications that lead to what they're about.
//!
//! Tauri's plugin shows notifications on a computer, but doesn't say when one
//! is clicked. On Windows Grace shows them herself, so that a click opens the
//! right page. Elsewhere, and whenever that fails, the plugin shows them. And
//! on all three: when Grace is opened soon after a notification, which says
//! "Open Grace", she opens at the page it was about.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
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
    #[cfg(windows)]
    match toast::show(app, &title, &body, page) {
        Ok(true) => return,
        Ok(false) => {}
        Err(err) => eprintln!("Grace couldn't show a notification she can follow: {err}"),
    }
    let _ = app.notification().builder().title(title).body(body).show();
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

/// Windows' own notifications, which say when they're clicked.
#[cfg(windows)]
mod toast {
    use super::Last;
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use tauri::{AppHandle, Manager};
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
            let (app, page) = (app_handle.clone(), page.clone());
            let _ = app_handle.run_on_main_thread(move || {
                app.state::<Last>().set(page);
                crate::open_window(&app);
            });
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
        let (title, body) = (escaped(title), escaped(body));
        format!(
            r#"<toast><visual><binding template="ToastGeneric"><text>{title}</text><text>{body}</text></binding></visual><audio silent="true"/></toast>"#
        )
    }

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

    #[test]
    fn a_page_cannot_bring_a_script_along() {
        assert_eq!(script("/problems/4"), "location.hash = '#/problems/4'");
        assert_eq!(script("/a';x()//"), "location.hash = '#/ax//'");
    }
}
