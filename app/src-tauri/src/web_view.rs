//! The WebView2 environment behind Grace's window, on Windows.
//!
//! If the web view crashes, Windows can send Microsoft a report that holds some
//! of what was open, and Grace shows people's AI sessions. WebView2 keeps these
//! reports on the computer when it's asked to, but `wry`, which draws Tauri's
//! windows, has no setting for that. So Grace makes the environment herself.
//!
//! It replaces the one `wry` would make, so everything else here is what `wry`
//! 0.55.1 sets in `src/webview2/mod.rs`. Read that file again when `wry`
//! changes: `ui/src/web-view.test.ts` fails until the version here matches
//! Cargo.lock. These settings now live here, not in `tauri.conf.json`:
//! `additionalBrowserArgs`, `scrollBarStyle`, `browserExtensionsEnabled`,
//! `proxyUrl` and `dataDirectory`.

// Windows' own functions can't be called without it. The rest of the app
// denies it (Cargo.toml).
#![allow(unsafe_code)]

use std::path::Path;
use std::sync::mpsc;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2Environment,
    ICoreWebView2EnvironmentOptions,
};
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2EnvironmentCompletedHandler, wait_with_pump,
};
use windows::Win32::Foundation::{E_POINTER, E_UNEXPECTED};
use windows::Win32::Globalization::{
    GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, MAX_LOCALE_NAME,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::core::{Error, HSTRING, PCWSTR};

/// What `wry` passes: no mini menu on selected text, no SmartScreen (it would
/// send Microsoft the addresses Grace's window opens), and its autoplay default.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
     --autoplay-policy=no-user-gesture-required";

/// The language Windows shows its own menus in, such as "en-GB".
fn system_language() -> String {
    let mut name = [0u16; MAX_LOCALE_NAME as usize];
    // SAFETY: Windows writes at most the length of `name`, which outlives the call.
    let length = unsafe {
        LCIDToLocaleName(
            u32::from(GetUserDefaultUILanguage()),
            Some(&mut name),
            LOCALE_ALLOW_NEUTRAL_NAMES,
        )
    };
    // The length counts the closing zero, and is 0 when Windows can't say.
    let length = usize::try_from(length).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(&name[..length])
}

/// Extensions off and the default scroll bars are `wry`'s settings too, and
/// already the defaults here.
fn options() -> ICoreWebView2EnvironmentOptions {
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: nothing else has seen `options` yet, so nothing reads it meanwhile.
    unsafe {
        options.set_additional_browser_arguments(BROWSER_ARGS.to_string());
        options.set_language(system_language());
        // "Custom" means the app handles crash reports, so Windows doesn't send
        // them. Grace leaves them where WebView2 writes them.
        options.set_is_custom_crash_reporting_enabled(true);
    }
    options.into()
}

/// Makes the environment, with the web view's data in `data_folder`. Call it
/// on the main thread, which handles window messages while it waits.
pub fn environment(data_folder: &Path) -> webview2_com::Result<ICoreWebView2Environment> {
    let (tx, rx) = mpsc::channel();
    let done = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |result, environment| {
            let made = result.and_then(|()| environment.ok_or_else(|| Error::from(E_POINTER)));
            tx.send(made).map_err(|_| Error::from(E_UNEXPECTED))
        },
    ));
    // SAFETY: every argument outlives the call, and WebView2 keeps its own
    // references to the options and the handler. Starting COM again on a thread
    // that has it is harmless, so its result doesn't matter.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(data_folder),
            &options(),
            &done,
        )?;
    }
    Ok(wait_with_pump(rx)??)
}

#[cfg(test)]
mod tests {
    use super::*;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_SCROLLBAR_STYLE, COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT,
        ICoreWebView2EnvironmentOptions3, ICoreWebView2EnvironmentOptions6,
        ICoreWebView2EnvironmentOptions8,
    };
    use webview2_com::take_pwstr;
    use windows::core::{BOOL, Interface, PWSTR};

    /// Asks the way WebView2 does, through its own interfaces.
    #[test]
    fn crash_reports_stay_on_the_computer() {
        let options: ICoreWebView2EnvironmentOptions3 = options().cast().unwrap();
        let mut on = BOOL::default();
        unsafe { options.IsCustomCrashReportingEnabled(&mut on) }.unwrap();
        assert!(on.as_bool());
    }

    #[test]
    fn the_rest_is_what_wry_sets() {
        let options = options();
        let (mut args, mut language) = (PWSTR::null(), PWSTR::null());
        let mut extensions = BOOL::from(true);
        let mut scroll_bars = COREWEBVIEW2_SCROLLBAR_STYLE(-1);
        unsafe {
            options.AdditionalBrowserArguments(&mut args).unwrap();
            options.Language(&mut language).unwrap();
            options
                .cast::<ICoreWebView2EnvironmentOptions6>()
                .and_then(|options| options.AreBrowserExtensionsEnabled(&mut extensions))
                .unwrap();
            options
                .cast::<ICoreWebView2EnvironmentOptions8>()
                .and_then(|options| options.ScrollBarStyle(&mut scroll_bars))
                .unwrap();
        }
        assert_eq!(
            take_pwstr(args),
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
             --autoplay-policy=no-user-gesture-required"
        );
        let language = take_pwstr(language);
        assert!(
            !language.is_empty() && !language.contains('\0'),
            "{language:?}"
        );
        assert!(!extensions.as_bool());
        assert_eq!(scroll_bars, COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT);
    }
}
