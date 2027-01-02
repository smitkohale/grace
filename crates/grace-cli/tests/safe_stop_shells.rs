//! Safe stop as it runs on people's computers: its hooks started by the
//! shells that the AIs use, a project that's too big for the 2 seconds, and
//! going back from real terminals. On throwaway repositories only.

use grace_core::{checkpoints, claude_settings, codex_settings, safe_stop, sidecar};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// A person's home, with a space and a letter that isn't English in its name.
struct Home {
    dir: tempfile::TempDir,
    project: PathBuf,
}

fn git(folder: &Path, args: &[&str]) {
    let mut git = Command::new("git");
    let done = git.arg("-C").arg(folder).args(args).output().unwrap();
    assert!(done.status.success(), "git {args:?}");
}

impl Home {
    fn new() -> Home {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Zoë Test User").join("Projects");
        let project = project.join("Maple & Moss");
        let home = Home { dir, project };
        home.add(&home.project);
        fs::create_dir_all(home.user().join(".codex/sessions")).unwrap();
        // As the app puts it there.
        let cli = sidecar::installed_cli(&home.grace_home());
        fs::create_dir_all(cli.parent().unwrap()).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_grace"), cli).unwrap();
        let reads = "[tools.codex]\nenabled = true\n";
        fs::write(home.grace_home().join("config.toml"), reads).unwrap();
        home
    }

    /// A project in git, with one file and a chat in Claude Code.
    fn add(&self, project: &Path) {
        fs::create_dir_all(project).unwrap();
        git(project, &["init", "-q"]);
        fs::write(project.join("menu.txt"), "tea\n").unwrap();
        let name = project.file_name().unwrap();
        let chats = self.user().join(".claude/projects").join(name);
        fs::create_dir_all(&chats).unwrap();
        let chat = json!({
            "type": "user", "sessionId": name.to_string_lossy(), "cwd": project, "uuid": "u1",
            "timestamp": "2026-12-17T08:00:00.000Z",
            "message": { "role": "user", "content": "Make the tea menu printable" }
        });
        let file = format!("{}.jsonl", name.to_string_lossy());
        fs::write(chats.join(file), format!("{chat}\n")).unwrap();
    }

    fn user(&self) -> PathBuf {
        self.dir.path().join("Zoë Test User")
    }

    fn grace_home(&self) -> PathBuf {
        self.user().join(".grace")
    }

    /// `program` in the project, with this home.
    fn run(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.project)
            .env("GRACE_HOME", self.grace_home())
            .env("GRACE_DISCOVERY_HOME", self.user())
            .env("CLAUDE_CONFIG_DIR", self.user().join(".claude"))
            .env("CODEX_HOME", self.user().join(".codex"))
            .env("LOCALAPPDATA", self.dir.path().join("local"))
            .env("GRACE_OLLAMA_ADDR", "127.0.0.1:9");
        command
    }

    fn ok_in(&self, project: &Path, args: &[&str]) -> String {
        let mut grace = self.run(env!("CARGO_BIN_EXE_grace"));
        let output = grace.current_dir(project).args(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {}", said(&output));
        said(&output)
    }

    fn ok(&self, args: &[&str]) -> String {
        self.ok_in(&self.project, args)
    }

    #[cfg(windows)]
    fn menu(&self) -> String {
        fs::read_to_string(self.project.join("menu.txt")).unwrap()
    }

    fn write_menu(&self, text: &str) {
        fs::write(self.project.join("menu.txt"), text).unwrap();
    }

    fn checkpoints(&self) -> Vec<checkpoints::Checkpoint> {
        checkpoints::list(&self.project).unwrap()
    }

    /// What an AI gives a hook.
    fn input(&self, event: &str) -> String {
        json!({
            "session_id": "s1", "cwd": self.project, "hook_event_name": event,
            "source": "startup", "prompt": "Go on",
            "tool_name": "Bash", "tool_input": { "command": "rm menu.txt" }, "tool_use_id": "t1"
        })
        .to_string()
    }
}

fn said(output: &Output) -> String {
    let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
    format!("{}{}", text(&output.stdout), text(&output.stderr))
}

/// Starts it, gives it `input`, and waits for its end.
fn feed(mut command: Command, input: &str) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

/// Safe stop's own commands in an AI's settings, one for each event.
fn commands(settings: &Path) -> Vec<(String, String)> {
    let settings = fs::read_to_string(settings).unwrap();
    let settings: Value = serde_json::from_str(&settings).unwrap();
    let mut found = Vec::new();
    for (event, groups) in settings["hooks"].as_object().unwrap() {
        for group in groups.as_array().unwrap() {
            for hook in group["hooks"].as_array().unwrap() {
                let command = hook["command"].as_str().unwrap();
                if command.contains("safe-stop-for") {
                    found.push((event.clone(), command.to_string()));
                }
            }
        }
    }
    assert_eq!(found.len(), 3, "{found:?}");
    found
}

/// Git Bash, which comes with Git for Windows.
#[cfg(windows)]
fn git_for_windows(program: &str) -> PathBuf {
    let path = PathBuf::from(std::env::var_os("ProgramFiles").unwrap())
        .join("Git")
        .join(program);
    assert!(path.exists(), "no {}", path.display());
    path
}

type Shell = (&'static str, fn(&Home, &str) -> Command);

fn in_bash(home: &Home, line: &str) -> Command {
    #[cfg(windows)]
    let mut shell = home.run(git_for_windows(r"bin\bash.exe"));
    #[cfg(not(windows))]
    let mut shell = home.run("/bin/sh");
    shell.args(["-c", line]);
    shell
}

#[cfg(windows)]
fn in_powershell(home: &Home, line: &str) -> Command {
    let mut shell = home.run("powershell.exe");
    shell.args(["-NoProfile", "-Command", line]);
    shell
}

#[cfg(windows)]
fn in_command_prompt(home: &Home, line: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut shell = home.run("cmd.exe");
    shell.raw_arg(format!("/d /s /c \"{line}\""));
    shell
}

/// Claude Code runs hooks in Git Bash on Windows, Codex in the chat's shell.
#[test]
fn every_hook_works_in_the_shells_that_the_ais_use() {
    let claude: Vec<Shell> = vec![("bash", in_bash)];
    #[cfg(windows)]
    let codex: Vec<Shell> = vec![
        ("PowerShell", in_powershell),
        ("Command Prompt", in_command_prompt),
    ];
    #[cfg(not(windows))]
    let codex: Vec<Shell> = vec![("sh", in_bash)];

    let home = Home::new();
    home.ok(&["safe-stop", "on", "--yes"]);
    let settings = [
        (claude_settings::settings_path(&home.project), claude),
        (
            codex_settings::hooks_path(&home.user().join(".codex")),
            codex,
        ),
    ];
    let (mut turn, mut slow) = (0, 0);
    for (settings, shells) in settings {
        for (shell, start) in shells {
            for (event, command) in commands(&settings) {
                turn += 1;
                let about = format!("{event} in {shell}: {command}");
                home.write_menu(&format!("turn {turn}\n"));
                let had = home.checkpoints().len();
                if event == "UserPromptSubmit" {
                    // The person went back, and the AI hears of it.
                    let first = home.checkpoints().pop().unwrap().id;
                    let preview = checkpoints::preview(&home.project, &first).unwrap();
                    let now = grace_core::timefmt::now_ms();
                    let grace_home = home.grace_home();
                    safe_stop::go_back(
                        &grace_home,
                        &home.project,
                        &first,
                        &preview.seen,
                        true,
                        None,
                        now,
                    )
                    .unwrap();
                }
                let output = feed(start(&home, &command), &home.input(&event));
                assert!(output.status.success(), "{about}: {}", said(&output));
                let out = String::from_utf8_lossy(&output.stdout);
                if event == "UserPromptSubmit" {
                    assert!(
                        out.contains("additionalContext"),
                        "{about}: {}",
                        said(&output)
                    );
                } else {
                    assert_eq!(said(&output), "", "{about}");
                    if home.checkpoints().len() == had + 1 {
                        continue;
                    }
                    // On a busy computer the command goes ahead without one.
                    // Then the note shows that the hook got there. That it's
                    // in time is for `checkpoint_speed` to check.
                    let state = home.ok(&["safe-stop", "--json"]);
                    let state: Value = serde_json::from_str(&state).unwrap();
                    let missed = &state["missed"];
                    let why = missed[0]["text"].as_str().unwrap_or("no note says why");
                    println!("{about}: no checkpoint. {why}");
                    slow += 1;
                    let slow_enough =
                        event == "PreToolUse" && why.contains("longer than 2 seconds");
                    assert!(slow_enough, "{about}: {why}");
                    assert_eq!(missed.as_array().unwrap().len(), slow, "{about}: {missed}");
                }
            }
        }
    }
}

/// The git programs that work in `folder`.
fn gits(folder: &str) -> Vec<String> {
    let output = match cfg!(windows) {
        true => Command::new("powershell.exe")
            .args(["-NoProfile", "-Command"])
            .arg("(Get-CimInstance Win32_Process -Filter \"Name='git.exe'\").CommandLine")
            .output(),
        false => Command::new("ps").args(["-eo", "args"]).output(),
    };
    let text = String::from_utf8_lossy(&output.unwrap().stdout).into_owned();
    let lines = text
        .lines()
        .filter(|line| line.contains("git") && line.contains(folder));
    lines.map(String::from).collect()
}

/// With the real git, which on Windows is two programs: the one that's found
/// starts another one that does the work.
#[test]
fn a_project_too_big_for_the_time_lets_the_command_go_and_stops_git() {
    let home = Home::new();
    home.ok(&["safe-stop", "on", "--yes"]);
    // Packing these takes git far longer than it gets.
    git(&home.project, &["config", "core.looseCompression", "9"]);
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let noise: Vec<u8> = std::iter::repeat_with(|| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.to_le_bytes()
    })
    .take(1 << 17)
    .flatten()
    .collect();
    for n in 0..6 {
        let mut film = fs::File::create(home.project.join(format!("film {n}.mov"))).unwrap();
        for _ in 0..90 {
            film.write_all(&noise).unwrap();
        }
    }
    let settings = claude_settings::settings_path(&home.project);
    let mut all = commands(&settings).into_iter();
    let (_, command) = all.find(|(event, _)| event == "PreToolUse").unwrap();

    let started = Instant::now();
    let output = feed(in_bash(&home, &command), &home.input("PreToolUse"));
    let took = started.elapsed();
    let left = gits(home.dir.path().file_name().unwrap().to_str().unwrap());
    println!("The command could go on after {took:?}.");
    assert!(output.status.success());
    assert_eq!(said(&output), "");
    assert_eq!(left, Vec::<String>::new(), "git goes on by itself");
    assert!(took < Duration::from_millis(3500), "{took:?}");
    let state: Value = serde_json::from_str(&home.ok(&["safe-stop", "--json"])).unwrap();
    let missed = &state["missed"][0];
    let why = missed["text"].as_str().unwrap_or_default();
    assert!(why.contains("longer than 2 seconds"), "{state}");
    assert_eq!(missed["tool_use_id"], "t1");
}

/// A chat can name the project's folder otherwise than the system does:
/// through a link, or on Windows with short names such as `RUNNER~1`, as
/// GitHub's temporary folder has.
#[cfg(unix)]
#[test]
fn a_project_is_found_by_every_name_of_its_folder() {
    let home = Home::new();
    let link = home.user().join("shortcut");
    std::os::unix::fs::symlink(home.user().join("Projects"), &link).unwrap();
    home.add(&link.join("Tea Shop"));
    let here = home.user().join("Projects").join("Tea Shop");
    let out = home.ok_in(&here, &["safe-stop", "on", "--yes"]);
    assert!(out.contains("Safe stop is on in Tea Shop."), "{out}");
}

/// Undo of one leaves the other's alone, and the uninstaller takes out all.
#[test]
fn two_projects_are_turned_off_apart_and_uninstalled_together() {
    let home = Home::new();
    let other = home.user().join("Projects").join("Tea Shop");
    home.add(&other);
    let both = [home.project.clone(), other];
    let has = |project: &Path| {
        fs::read_to_string(claude_settings::settings_path(project))
            .unwrap_or_default()
            .contains("safe-stop-for")
    };
    let codex = codex_settings::hooks_path(&home.user().join(".codex"));
    let codex_has = || {
        fs::read_to_string(&codex)
            .unwrap_or_default()
            .contains("safe-stop-for")
    };
    let shown = || {
        let list = fs::read_to_string(home.grace_home().join("safe-stop-projects.txt"));
        let codex = fs::read_to_string(&codex);
        let changes = home.ok(&["changes"]);
        format!("list: {list:?}\nCodex: {codex:?}\n{changes}")
    };
    let turn_on = |project: &Path| {
        let out = home.ok_in(project, &["safe-stop", "on", "--yes"]);
        let undo = out.split("`grace undo ").skip(1);
        undo.map(|rest| rest.split('`').next().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    turn_on(&both[0]);
    assert_eq!((has(&both[0]), codex_has()), (true, true), "{}", shown());
    let second = turn_on(&both[1]);
    let all = (has(&both[0]), has(&both[1]), codex_has());
    assert_eq!(all, (true, true, true), "{}", shown());

    for change in second {
        home.ok(&["undo", &change]);
    }
    assert!(has(&both[0]) && !has(&both[1]) && codex_has());

    turn_on(&both[1]);
    home.ok(&["hook", "remove", "--all", "--yes"]);
    assert!(!has(&both[0]) && !has(&both[1]) && !codex_has());
    for project in &both {
        let kept = checkpoints::list(project).unwrap();
        assert!(!kept.is_empty(), "what was kept stays");
    }
}

/// Going back asks a person, so these open a real window, wait for the
/// question to show up in it, and type the answer.
#[cfg(windows)]
mod terminals {
    use super::*;
    use std::os::windows::process::CommandExt;

    /// Starts `$Program` with `$Line` in this window. Types `$Answer` when the
    /// question is there, and writes down what the window showed.
    const IN_A_WINDOW: &str = r#"
param($Program, $Line, $Answer, $Shown)
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Keys {
    [StructLayout(LayoutKind.Explicit, Size = 20)]
    public struct Key {
        [FieldOffset(0)] public ushort Kind;
        [FieldOffset(4)] public int Down;
        [FieldOffset(8)] public ushort Times;
        [FieldOffset(10)] public ushort Code;
        [FieldOffset(12)] public ushort Scan;
        [FieldOffset(14)] public ushort Letter;
        [FieldOffset(16)] public uint With;
    }
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateFileW(string name, uint access, uint share, IntPtr a, uint how, uint b, IntPtr c);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool WriteConsoleInputW(IntPtr console, Key[] keys, uint count, out uint written);
    public static void Type(string text) {
        IntPtr console = CreateFileW("CONIN$", 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero);
        foreach (char letter in text) {
            ushort code = (ushort)(letter == '\r' ? 13 : Char.ToUpper(letter));
            Key[] keys = new Key[2];
            for (int n = 0; n < 2; n++) {
                keys[n].Kind = 1;
                keys[n].Down = 1 - n;
                keys[n].Times = 1;
                keys[n].Code = code;
                keys[n].Letter = letter;
            }
            uint written;
            if (!WriteConsoleInputW(console, keys, 2, out written)) {
                throw new System.ComponentModel.Win32Exception();
            }
        }
    }
}
'@
function Screen {
    $size = $Host.UI.RawUI.BufferSize
    $all = New-Object System.Management.Automation.Host.Rectangle 0, 0, ($size.Width - 1), 60
    $cells = $Host.UI.RawUI.GetBufferContents($all)
    $lines = for ($y = 0; $y -lt $cells.GetLength(0); $y++) {
        (-join $(for ($x = 0; $x -lt $cells.GetLength(1); $x++) { $cells[$y, $x].Character })).TrimEnd()
    }
    ($lines -join "`n").TrimEnd()
}
try {
    $shell = Start-Process -FilePath $Program -ArgumentList $Line -NoNewWindow -PassThru
    $asked = $false
    for ($n = 0; $n -lt 300 -and -not $shell.HasExited; $n++) {
        if (-not $asked -and (Screen).Contains('Type yes to go back')) {
            [Keys]::Type("$Answer`r")
            $asked = $true
        }
        Start-Sleep -Milliseconds 100
    }
    $text = Screen
    if (-not $shell.HasExited) { taskkill.exe /t /f /pid $shell.Id | Out-Null; $text += "`n(still running)" }
} catch { $text = "$text`n$_" }
[IO.File]::WriteAllText($Shown, $text)
"#;

    /// A home whose menu an AI broke, and the checkpoint from before.
    fn broken() -> (Home, String) {
        let home = Home::new();
        home.ok(&["safe-stop", "on", "--yes"]);
        home.write_menu("broken\n");
        let id = home.checkpoints()[0].id.clone();
        (home, id)
    }

    /// A script that calls `script` with `args`, whatever is in them.
    fn calling(home: &Home, script: &Path, args: &[&str]) -> PathBuf {
        let all = std::iter::once(script.to_string_lossy().into_owned());
        let all = all.chain(args.iter().map(|arg| arg.to_string()));
        let all = all.map(|arg| format!("'{}'", arg.replace('\'', "''")));
        let call = all.collect::<Vec<_>>().join(" ");
        let start = home.dir.path().join("start.ps1");
        fs::write(&start, format!("\u{feff}& {call}\r\n")).unwrap();
        start
    }

    /// Runs `program` with `line` in a window of its own, and gives what it
    /// showed.
    fn in_a_window(home: &Home, program: &Path, line: &str, answer: &str) -> String {
        let script = home.dir.path().join("window.ps1");
        // With the mark that tells Windows PowerShell it's UTF-8.
        fs::write(&script, format!("\u{feff}{IN_A_WINDOW}")).unwrap();
        let shown = home.dir.path().join("shown.txt");
        let start = calling(
            home,
            &script,
            &[
                &program.to_string_lossy(),
                line,
                answer,
                &shown.to_string_lossy(),
            ],
        );
        // `start` opens a window whose input and output are really its own.
        let mut window = home.run("cmd.exe");
        window.env("PATH", with_grace()).raw_arg(format!(
            "/d /s /c \"start \"Grace\" /wait powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"{}\"\"",
            start.display()
        ));
        ends_and_shows(window, &shown)
    }

    /// Waits a minute at most, and gives what the script wrote down. Without
    /// pipes: a program left in the window would keep one open for ever.
    fn ends_and_shows(mut window: Command, shown: &Path) -> String {
        let quiet = window.stdin(Stdio::null()).stdout(Stdio::null());
        let mut running = quiet.stderr(Stdio::null()).spawn().unwrap();
        let started = Instant::now();
        while running.try_wait().unwrap().is_none() {
            if started.elapsed() > Duration::from_secs(60) {
                let id = running.id().to_string();
                let kill = ["/t", "/f", "/pid", &id];
                let _ = Command::new("taskkill.exe").args(kill).output();
                panic!("the window didn't end");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        fs::read_to_string(shown).unwrap_or_else(|err| panic!("nothing was written down: {err}"))
    }

    /// The path with this build's `grace` first, as if it were installed.
    fn with_grace() -> std::ffi::OsString {
        let grace = Path::new(env!("CARGO_BIN_EXE_grace")).parent().unwrap();
        let path = std::env::var_os("PATH").unwrap();
        let all = std::iter::once(grace.to_path_buf()).chain(std::env::split_paths(&path));
        std::env::join_paths(all).unwrap()
    }

    fn goes_back(program: &Path, line: impl Fn(&str) -> String) {
        let (home, id) = broken();
        let shown = in_a_window(&home, program, &line(&id), "no");
        assert!(shown.contains("Nothing was changed."), "{shown}");
        assert_eq!(home.menu(), "broken\n");
        let shown = in_a_window(&home, program, &line(&id), "yes");
        assert!(
            shown.contains("The files are back as they were."),
            "{shown}"
        );
        assert_eq!(home.menu(), "tea\n");
    }

    #[test]
    fn going_back_works_in_powershell() {
        goes_back(Path::new("powershell.exe"), |id| {
            format!("-NoProfile -Command \"grace safe-stop back {id}\"")
        });
    }

    #[test]
    fn going_back_works_in_the_command_prompt() {
        goes_back(Path::new("cmd.exe"), |id| {
            format!("/d /c grace safe-stop back {id}")
        });
    }

    /// As in Windows Terminal or VS Code.
    #[test]
    fn going_back_works_in_git_bash_in_a_terminal() {
        goes_back(&git_for_windows(r"bin\bash.exe"), |id| {
            format!("-c \"grace safe-stop back {id}\"")
        });
    }

    /// Types into Git Bash's own window, and waits for its end.
    const IN_MINTTY: &str = r#"
param($Mintty, $Line, $Log, $Shown)
Add-Type -Namespace Win -Name Api -MemberDefinition '[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window, uint message, IntPtr letter, IntPtr more);'
function Logged { if (Test-Path $Log) { "" + (Get-Content -Raw $Log) } else { "" } }
$text = ''
try {
    $window = Start-Process -FilePath $Mintty -ArgumentList $Line -PassThru
    $null = $window.Handle
    $asked = $false
    for ($n = 0; $n -lt 200 -and -not $window.HasExited; $n++) {
        $window.Refresh()
        if (-not $asked -and (Logged).Contains('Type yes to go back')) {
            foreach ($letter in "yes`r".ToCharArray()) {
                [void][Win.Api]::PostMessageW($window.MainWindowHandle, 0x102, [IntPtr][int]$letter, [IntPtr]1)
            }
            $asked = $true
        }
        Start-Sleep -Milliseconds 100
    }
    $text += "asked: $asked, window: $($window.MainWindowHandle), ended: $($window.HasExited) $($window.ExitCode) after $n`n"
    if (-not $window.HasExited) {
        $text += Get-CimInstance Win32_Process | Where-Object { $_.Name -match '^(grace|bash|mintty|conhost)' } |
            ForEach-Object { "$($_.Name) $($_.ProcessId) in $($_.ParentProcessId): $($_.CommandLine)`n" }
        taskkill.exe /t /f /pid $window.Id | Out-Null
    }
} catch { $text += "$_`n" }
[IO.File]::WriteAllText($Shown, $text + (Logged))
"#;

    /// Git Bash from the Start menu has a window of its own, mintty, which
    /// isn't a Windows console.
    #[test]
    fn going_back_works_in_git_bashs_own_window() {
        let (home, id) = broken();
        let script = home.dir.path().join("mintty.ps1");
        fs::write(&script, format!("\u{feff}{IN_MINTTY}")).unwrap();
        let log = home.dir.path().join("log.txt");
        let shown = home.dir.path().join("shown.txt");
        // As Git Bash writes it: /c/Users/...
        let named = log
            .to_string_lossy()
            .replace('\\', "/")
            .replacen(':', "", 1);
        // It would hand over to a copy of itself otherwise, and end at once.
        let stay = "-o Daemonize=no";
        let line =
            format!("{stay} -l \"/{named}\" -e /usr/bin/bash -c \"grace safe-stop back {id}\"");
        let mintty = git_for_windows(r"usr\bin\mintty.exe");
        let start = calling(
            &home,
            &script,
            &[
                &mintty.to_string_lossy(),
                &line,
                &log.to_string_lossy(),
                &shown.to_string_lossy(),
            ],
        );
        let mut window = home.run("powershell.exe");
        window
            .env("PATH", with_grace())
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&start);
        let shown = ends_and_shows(window, &shown);
        assert!(
            shown.contains("The files are back as they were."),
            "{shown}"
        );
        assert_eq!(home.menu(), "tea\n");
    }
}
