//! Opening another AI with the hand-off note typed in (spec §8.5 and §9).
//!
//! Each of these apps has links that start a chat with text in its message
//! box, and none of them sends it: the person reads it and presses Enter.
//! Grace builds every link herself, from the project and the tool.

use crate::discover::{self, DiscoveryEnv};
use crate::{ToolId, process};
use anyhow::{Context, Result};
use serde::Serialize;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Windows passes on links of up to about 2,000 characters.
const LONGEST_LINK: usize = 2_000;
/// One that goes to a program directly can be longer. 11,612 characters
/// reached VS Code (1.151).
const LONGEST_ARGUMENT: usize = 10_000;
/// How long VS Code gets to open the project before it's given the link. A
/// VS Code that's already open is done sooner, and says so.
const OPENS_WITHIN: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum App {
    /// Codex's own app.
    Codex,
    /// Codex in VS Code, as its extension.
    VsCode,
    /// The Claude app, which has Claude Code in it.
    Claude,
}

impl App {
    /// As it's called in a sentence.
    pub fn display_name(self) -> &'static str {
        match self {
            App::Codex => "the Codex app",
            App::VsCode => "VS Code",
            App::Claude => "the Claude app",
        }
    }
}

/// An app on this computer that can start a chat with the note typed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub app: App,
    /// VS Code's own program.
    program: Option<PathBuf>,
}

/// How Grace opens an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    pub app: App,
    /// Whether the link has the note. A long one is left for the person to
    /// paste.
    pub filled: bool,
    /// The programs to start, one after the other, with what they get.
    commands: Vec<(PathBuf, Vec<OsString>)>,
}

/// The app that starts a chat with `tool`, if this computer has one that Grace
/// knows how to open.
pub fn find(tool: ToolId, env: &DiscoveryEnv) -> Option<Found> {
    let by_link = |app| Found { app, program: None };
    match tool {
        ToolId::ClaudeCode if (env.opens_links)("claude") => Some(by_link(App::Claude)),
        ToolId::Codex if (env.opens_links)("codex") => Some(by_link(App::Codex)),
        ToolId::Codex => {
            discover::vscode_extension(env, "openai.chatgpt-")?;
            Some(Found {
                app: App::VsCode,
                program: Some(vs_code(env)?),
            })
        }
        _ => None,
    }
}

/// Whether an app on this computer opens links that start with `scheme`.
pub fn handles(scheme: &str) -> bool {
    if crate::paths::is_test_home() {
        false
    } else if cfg!(windows) {
        let mut query = process::command("reg");
        query.args(["query", &format!(r"HKCR\{scheme}"), "/v", "URL Protocol"]);
        query
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        query.status().is_ok_and(|status| status.success())
    } else if cfg!(target_os = "macos") {
        let app = match scheme {
            "claude" => "Claude.app",
            "codex" => "Codex.app",
            _ => return false,
        };
        let home = crate::paths::home_dir().map(|home| home.join("Applications"));
        let folders = [Some(PathBuf::from("/Applications")), home];
        let mut folders = folders.into_iter().flatten();
        folders.any(|folder| folder.join(app).exists())
    } else {
        let mut query = process::command("xdg-mime");
        query.args(["query", "default", &format!("x-scheme-handler/{scheme}")]);
        let output = query.stdin(Stdio::null()).output();
        output.is_ok_and(|output| !output.stdout.trim_ascii().is_empty())
    }
}

/// VS Code's own program. On a Mac, its app.
fn vs_code(env: &DiscoveryEnv) -> Option<PathBuf> {
    if cfg!(windows) {
        let beside_its_command = || {
            let command = env.find_executable("code")?;
            let program = command.parent()?.parent()?.join("Code.exe");
            program.is_file().then_some(program)
        };
        env.local(&["Programs", "Microsoft VS Code", "Code.exe"])
            .or_else(beside_its_command)
    } else if cfg!(target_os = "macos") {
        let app = "Applications/Visual Studio Code.app";
        let mut places = [env.home.join(app), Path::new("/").join(app)].into_iter();
        places.find(|place| place.exists())
    } else {
        env.find_executable("code")
    }
}

impl Found {
    pub fn opening(&self, note: &str, folder: &Path) -> Opening {
        let direct = cfg!(windows) && self.program.is_some();
        let longest = if direct {
            LONGEST_ARGUMENT
        } else {
            LONGEST_LINK
        };
        let mut url = link(self.app, Some(note), &folder.to_string_lossy());
        let filled = url.len() <= longest;
        if !filled {
            url = link(self.app, None, &folder.to_string_lossy());
        }
        let url = OsString::from(url);
        let folder = folder.as_os_str().to_os_string();
        let first = self.program.as_ref().map(|code| match code {
            code if cfg!(target_os = "macos") => (
                PathBuf::from("open"),
                vec!["-a".into(), code.into(), folder],
            ),
            code => (code.clone(), vec![folder]),
        });
        Opening {
            app: self.app,
            filled,
            commands: first.into_iter().chain([self.follows(url)]).collect(),
        }
    }

    /// Codex's list of hooks, where the person presses Trust. Its own app has
    /// a link only to its settings.
    pub fn hooks_page(&self) -> Opening {
        let page = match self.app {
            App::VsCode => "vscode://openai.chatgpt/settings/hooks-settings",
            _ => "codex://settings",
        };
        Opening {
            app: self.app,
            filled: false,
            commands: vec![self.follows(page.into())],
        }
    }

    /// The program that opens this app's link, with what it gets.
    fn follows(&self, url: OsString) -> (PathBuf, Vec<OsString>) {
        match &self.program {
            Some(code) if cfg!(windows) => {
                (code.clone(), vec!["--open-url".into(), "--".into(), url])
            }
            None if cfg!(windows) => {
                let opens_links = "url.dll,FileProtocolHandler".into();
                ("rundll32".into(), vec![opens_links, url])
            }
            _ if cfg!(target_os = "macos") => ("open".into(), vec![url]),
            _ => ("xdg-open".into(), vec![url]),
        }
    }
}

impl Opening {
    /// Starts the app, without waiting until it's there.
    pub fn start(&self) -> Result<()> {
        for (index, (program, args)) in self.commands.iter().enumerate() {
            let mut command = process::command(program);
            command
                .args(args)
                // VS Code would run as something else with this set, as it is
                // for programs that another app of its kind starts.
                .env_remove("ELECTRON_RUN_AS_NODE")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let mut started = command
                .spawn()
                .with_context(|| format!("{} didn't start", program.display()))?;
            let more = index + 1 < self.commands.len();
            let since = Instant::now();
            while more && since.elapsed() < OPENS_WITHIN && matches!(started.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(50));
            }
            // Outside Windows, a program that has ended stays listed until
            // someone asks how it went.
            std::thread::spawn(move || started.wait());
        }
        Ok(())
    }
}

/// The link that starts a chat in `folder`, with `note` in its message box.
fn link(app: App, note: Option<&str>, folder: &str) -> String {
    let (start, note, folder) = match app {
        App::Codex => (
            "codex://new",
            note.map(|note| ("prompt", encoded(note))),
            Some(("path", encoded(folder))),
        ),
        App::Claude => (
            "claude://code/new",
            note.map(|note| ("q", encoded(note))),
            Some(("folder", encoded(folder))),
        ),
        // VS Code decodes the link, and then the extension does.
        App::VsCode => (
            "vscode://openai.chatgpt/",
            note.map(|note| ("prompt", encoded(&encoded(note)))),
            None,
        ),
    };
    let mut link = start.to_string();
    for (index, (name, value)) in [note, folder].into_iter().flatten().enumerate() {
        let before = if index == 0 { '?' } else { '&' };
        link += &format!("{before}{name}={value}");
    }
    link
}

/// Text as a link can hold it: only letters, digits and `-._~` stay.
fn encoded(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(char::from(byte));
            }
            _ => encoded += &format!("%{byte:02X}"),
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const NOTE: &str = "Please carry on with my work in Maple & Moss.\n\
        Last asked: “100% of the prices + taxes, see #4?”\n\
        In progress: “चाय के दाम” 🍵 = tea\n\
        Grace hand-off 7K2F";
    const FOLDER: &str = r"C:\Projects\Maple & Moss";

    /// Text with each `%41` read as the letter it stands for.
    fn decoded(text: &str) -> String {
        let mut bytes = Vec::new();
        let mut rest = text.as_bytes();
        while let Some((&byte, after)) = rest.split_first() {
            rest = after;
            if byte == b'%' {
                let hex = std::str::from_utf8(&after[..2]).unwrap();
                bytes.push(u8::from_str_radix(hex, 16).unwrap());
                rest = &after[2..];
            } else {
                bytes.push(byte);
            }
        }
        String::from_utf8(bytes).unwrap()
    }

    /// The values in a link, as a web page's own code reads them.
    fn values(link: &str) -> Vec<(String, String)> {
        let (_, query) = link.split_once('?').unwrap();
        let query = query.split('#').next().unwrap();
        let pairs = query.split('&').map(|pair| pair.split_once('=').unwrap());
        pairs
            .map(|(name, value)| (name.to_string(), decoded(&value.replace('+', " "))))
            .collect()
    }

    fn pair(name: &str, value: &str) -> (String, String) {
        (name.to_string(), value.to_string())
    }

    fn environment(home: &Path) -> DiscoveryEnv {
        DiscoveryEnv {
            grace_home: home.join("grace"),
            claude_home: home.join(".claude"),
            path_dirs: vec![],
            local_app_data: Some(home.join("AppData")),
            codex_home: home.join(".codex"),
            gemini_home: home.join(".gemini"),
            ollama_addr: ([127, 0, 0, 1], 9).into(),
            opens_links: |_| false,
            home: home.to_path_buf(),
        }
    }

    /// Puts something at `path`, as an installed program would.
    fn installed(path: &Path) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
        path.to_path_buf()
    }

    /// VS Code where its installer puts it, and what opens it.
    fn vscode(env: &mut DiscoveryEnv) -> PathBuf {
        let home = env.home.clone();
        if cfg!(windows) {
            installed(&home.join("AppData/Programs/Microsoft VS Code/Code.exe"))
        } else if cfg!(target_os = "macos") {
            let app = home.join("Applications/Visual Studio Code.app");
            fs::create_dir_all(&app).unwrap();
            app
        } else {
            env.path_dirs.push(home.join("bin"));
            installed(&home.join("bin/code"))
        }
    }

    #[test]
    fn the_apps_get_the_note_and_the_folder_as_they_are() {
        let codex = link(App::Codex, Some(NOTE), FOLDER);
        assert!(codex.starts_with("codex://new?"), "{codex}");
        assert_eq!(values(&codex), [pair("prompt", NOTE), pair("path", FOLDER)]);
        let claude = link(App::Claude, Some(NOTE), FOLDER);
        assert!(claude.starts_with("claude://code/new?"), "{claude}");
        assert_eq!(values(&claude), [pair("q", NOTE), pair("folder", FOLDER)]);
        // Nothing in a link can end it early, or start another program.
        for link in [codex, claude] {
            let plain = |c: char| c.is_ascii_alphanumeric() || "-._~:/?&=%".contains(c);
            assert!(link.chars().all(plain), "{link}");
        }
    }

    /// VS Code decodes a link before the extension does so again.
    #[test]
    fn vs_code_gets_the_note_through_two_readings() {
        let link = link(App::VsCode, Some(NOTE), FOLDER);
        assert!(
            link.starts_with("vscode://openai.chatgpt/?prompt="),
            "{link}"
        );
        let (start, query) = link.split_once('?').unwrap();
        let once = format!("{start}?{}", decoded(query));
        // A web address loses its line breaks, so there can't be any now.
        assert!(!once.contains(['\n', '#', '+']), "{once}");
        assert_eq!(values(&once), [pair("prompt", NOTE)]);
    }

    #[test]
    fn knows_whether_an_app_opens_a_kind_of_link() {
        assert!(!handles("grace-nobody-has-this"));
        // Every Windows has this one.
        assert!(!cfg!(windows) || handles("http"));
    }

    #[test]
    fn finds_the_app_that_opens_each_tool() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = environment(dir.path());
        let app = |tool, env: &DiscoveryEnv| find(tool, env).map(|found| found.app);
        assert_eq!(app(ToolId::ClaudeCode, &env), None);
        assert_eq!(app(ToolId::Codex, &env), None);
        env.opens_links = |scheme| scheme == "claude";
        assert_eq!(app(ToolId::ClaudeCode, &env), Some(App::Claude));
        // VS Code alone isn't enough: Codex is its extension.
        vscode(&mut env);
        assert_eq!(app(ToolId::Codex, &env), None);
        let extension = dir.path().join(".vscode/extensions/openai.chatgpt-26.1.0");
        fs::create_dir_all(extension).unwrap();
        assert_eq!(app(ToolId::Codex, &env), Some(App::VsCode));
        // Codex's own app opens the folder too, so it comes first.
        env.opens_links = |_| true;
        assert_eq!(app(ToolId::Codex, &env), Some(App::Codex));
        assert_eq!(app(ToolId::Ollama, &env), None);
    }

    #[cfg(windows)]
    #[test]
    fn finds_vs_code_by_its_command_when_its_somewhere_else() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = environment(dir.path());
        fs::create_dir_all(dir.path().join(".vscode/extensions/openai.chatgpt-26.1.0")).unwrap();
        let program = installed(&dir.path().join("Tools/VS Code/Code.exe"));
        installed(&dir.path().join("Tools/VS Code/bin/code.cmd"));
        env.path_dirs.push(dir.path().join("Tools/VS Code/bin"));
        let found = find(ToolId::Codex, &env).unwrap();
        assert_eq!(found.program, Some(program));
    }

    /// A link to the Codex extension can't name a folder, so VS Code opens
    /// the project first.
    #[test]
    fn vs_code_opens_the_project_and_then_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = environment(dir.path());
        let program = vscode(&mut env);
        fs::create_dir_all(dir.path().join(".vscode/extensions/openai.chatgpt-26.1.0")).unwrap();
        let found = find(ToolId::Codex, &env).unwrap();
        let opening = found.opening(NOTE, Path::new(FOLDER));
        assert_eq!((opening.app, opening.filled), (App::VsCode, true));
        let link = OsString::from(link(App::VsCode, Some(NOTE), FOLDER));
        let folder = OsString::from(FOLDER);
        let expected = if cfg!(windows) {
            let open = vec!["--open-url".into(), "--".into(), link];
            vec![(program.clone(), vec![folder]), (program, open)]
        } else if cfg!(target_os = "macos") {
            let open = PathBuf::from("open");
            let project = vec!["-a".into(), program.into_os_string(), folder];
            vec![(open.clone(), project), (open, vec![link])]
        } else {
            vec![(program, vec![folder]), ("xdg-open".into(), vec![link])]
        };
        assert_eq!(opening.commands, expected);
    }

    #[test]
    fn the_other_apps_open_by_their_link_alone() {
        let found = Found {
            app: App::Claude,
            program: None,
        };
        let opening = found.opening(NOTE, Path::new(FOLDER));
        assert!(opening.filled);
        let [(program, args)] = opening.commands.as_slice() else {
            panic!("{:?}", opening.commands);
        };
        let expected = match () {
            () if cfg!(windows) => "rundll32",
            () if cfg!(target_os = "macos") => "open",
            () => "xdg-open",
        };
        assert_eq!(program, Path::new(expected));
        let link = OsString::from(link(App::Claude, Some(NOTE), FOLDER));
        assert_eq!(args.last(), Some(&link));
    }

    /// The page with the Trust button. The app's link only goes as far as its
    /// settings.
    #[test]
    fn opens_the_page_where_a_hook_is_trusted() {
        let last = |app, program| {
            let opening = Found { app, program }.hooks_page();
            assert_eq!((opening.app, opening.commands.len()), (app, 1));
            let (_, args) = opening.commands.last().unwrap();
            args.last().unwrap().to_str().unwrap().to_string()
        };
        assert_eq!(
            last(App::VsCode, Some(PathBuf::from("Code.exe"))),
            "vscode://openai.chatgpt/settings/hooks-settings"
        );
        assert_eq!(last(App::Codex, None), "codex://settings");
    }

    #[test]
    fn a_note_too_long_for_a_link_is_left_to_paste() {
        let long = format!("Last asked: “{}”\n{NOTE}", "चाय".repeat(100));
        let opening = |app: App, note: &str| {
            let program = (app == App::VsCode).then(|| PathBuf::from("Code.exe"));
            Found { app, program }.opening(note, Path::new(FOLDER))
        };
        for app in [App::Codex, App::Claude] {
            let opened = opening(app, &long);
            assert!(!opened.filled);
            // The chat still starts in the right folder.
            let (_, args) = opened.commands.last().unwrap();
            let empty = OsString::from(link(app, None, FOLDER));
            assert_eq!(args.last(), Some(&empty));
            assert_eq!(values(empty.to_str().unwrap()).len(), 1);
        }
        assert_eq!(opening(App::VsCode, &long).filled, cfg!(windows));
        let longer = long.repeat(5);
        assert!(!opening(App::VsCode, &longer).filled);
        assert_eq!(link(App::VsCode, None, FOLDER), "vscode://openai.chatgpt/");
    }
}
