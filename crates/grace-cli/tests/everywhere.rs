//! `grace pack` and `grace proxy` (spec §8.7).

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

struct Home {
    dir: tempfile::TempDir,
    project: PathBuf,
}

/// A home with one Claude Code session in a project with a rule.
fn home() -> Home {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Projects").join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/claude_code/basic.jsonl");
    let old = serde_json::to_string(r"C:\Users\Test User\Projects\Maple & Moss").unwrap();
    let new = serde_json::to_string(&project.display().to_string()).unwrap();
    let text = fs::read_to_string(fixture).unwrap();
    assert!(text.contains(&old), "the fixture's folder changed");
    let sessions = dir.path().join(".claude/projects/maple");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(
        sessions.join("11111111-1111-4111-8111-111111111111.jsonl"),
        text.replace(&old, &new),
    )
    .unwrap();
    let home = Home { dir, project };
    fs::write(
        home.project.join("AGENTS.md"),
        "- [R1] Use pnpm, never npm.\n",
    )
    .unwrap();
    let init = home
        .grace(&["init"])
        .current_dir(&home.project)
        .output()
        .unwrap();
    assert!(init.status.success(), "{}", err(&init));
    home
}

impl Home {
    fn grace(&self, args: &[&str]) -> Command {
        let root = self.dir.path();
        let mut command = Command::new(env!("CARGO_BIN_EXE_grace"));
        command
            .args(args)
            .env("GRACE_HOME", root.join("grace home"))
            .env("GRACE_DISCOVERY_HOME", root)
            .env("CLAUDE_CONFIG_DIR", root.join(".claude"))
            .env("CODEX_HOME", root.join(".codex"))
            .env("LOCALAPPDATA", root.join("local"))
            .env("PATH", root.join("empty"))
            .env("GRACE_OLLAMA_ADDR", "127.0.0.1:9")
            .current_dir(root);
        command
    }
}

fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_pack_is_printed_alone_so_it_can_be_piped() {
    let home = home();
    let args = ["pack", "Maple & Moss", "--for", "claude"];
    let output = home.grace(&args).output().unwrap();
    assert!(output.status.success(), "{}", err(&output));
    let pack = out(&output);
    assert!(pack.starts_with("Please help me with my project Maple & Moss."));
    assert!(pack.contains("- [R1] Use pnpm, never npm."), "{pack}");
    assert!(pack.ends_with("Fix the loader\n"), "{pack}");
    // What a person wants to know about it is beside it.
    let about = err(&output);
    assert!(about.contains("of 4,000 tokens"), "{about}");
    assert!(about.contains("Nothing was left out."), "{about}");
}

#[test]
fn a_small_pack_says_what_was_left_out() {
    let home = home();
    let args = ["pack", "--for", "generic", "--budget", "130"];
    let output = home.grace(&args).output().unwrap();
    assert!(output.status.success(), "{}", err(&output));
    assert!(err(&output).contains("Left out: "), "{}", err(&output));

    let args = ["pack", "--for", "generic", "--budget", "5"];
    let output = home.grace(&args).output().unwrap();
    assert!(!output.status.success());
    assert!(out(&output).is_empty());
    assert!(err(&output).contains("isn't enough"), "{}", err(&output));
}

/// A stand-in Ollama whose models all run elsewhere.
fn ollama() -> std::net::SocketAddr {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let (mut line, mut length) = (String::new(), 0);
            while line != "\r\n" {
                line.clear();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let _ = reader.read_exact(&mut vec![0; length]);
            let body = r#"{"remote_host":"https://ollama.com:443"}"#;
            let length = body.len();
            let _ = write!(
                &stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{body}"
            );
        }
    });
    addr
}

struct Kill(std::process::Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_proxy_says_where_it_is_and_asks_about_cloud_models() {
    let home = home();
    let mut child = home
        .grace(&["proxy", "ollama", "--port", "0"])
        .env("GRACE_OLLAMA_ADDR", ollama().to_string())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let _kill = Kill(child);
    let first = lines.next().unwrap().unwrap();
    let address = first.split("http://").nth(1).unwrap();
    let address = address.split_whitespace().next().unwrap().to_string();

    let ask = {
        let address = address.clone();
        move || {
            let body = r#"{"model":"big:cloud","prompt":"hello"}"#;
            let mut stream = TcpStream::connect(&address).unwrap();
            let length = body.len();
            write!(
                stream,
                "POST /api/generate HTTP/1.1\r\nHost: {address}\r\nContent-Length: {length}\r\n\r\n{body}"
            )
            .unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer[9..12].to_string()
        }
    };
    let waiting = std::thread::spawn(ask.clone());
    let said = lines
        .by_ref()
        .map(Result::unwrap)
        .find(|line| line.contains("grace proxy allow"));
    assert!(said.unwrap().contains("grace proxy allow big:cloud"));
    let answer = home.grace(&["proxy", "allow", "big:cloud"]).output();
    assert!(answer.unwrap().status.success());
    assert_eq!(waiting.join().unwrap(), "200");
    let answer = home.grace(&["proxy", "block", "big:cloud"]).output();
    assert!(answer.unwrap().status.success());
    assert_eq!(ask(), "403");

    // The chat is kept beside the answer, so it can be there a moment later.
    let started = Instant::now();
    loop {
        let sessions = home.grace(&["sessions", "--no-scan"]).output().unwrap();
        if out(&sessions).contains("Single prompts to big:cloud") {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "never kept");
        std::thread::sleep(Duration::from_millis(50));
    }
}
