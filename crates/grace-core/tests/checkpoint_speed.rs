//! Safe stop in a big project: 20,000 files, and what a risky command waits
//! for. It writes them all, so it runs on its own, in a release build:
//! `cargo test --release -p grace-core --test checkpoint_speed -- --ignored --nocapture`.

use grace_core::checkpoints::{self, Reason};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const FILES: usize = 20_000;
const NOW: i64 = 1_798_786_800_000;

fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git").arg("-C").arg(dir).args(args).output();
    assert!(done.unwrap().status.success(), "git {args:?}");
}

/// Three times, since a shared computer can be busy for one. The best counts.
fn takes(what: &str, mut each: impl FnMut(i64)) -> Duration {
    let mut times: Vec<Duration> = (0..3)
        .map(|n| {
            let started = Instant::now();
            each(n);
            started.elapsed()
        })
        .collect();
    times.sort();
    println!("{what}: {times:.2?}");
    times[0]
}

#[test]
#[ignore = "writes 20,000 files; run in release with --ignored --nocapture"]
fn a_risky_command_in_a_big_project_waits_less_than_a_second() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("Café menü");
    for n in 0..FILES {
        let folder = dir.join("big").join((n / 200).to_string());
        if n % 200 == 0 {
            fs::create_dir_all(&folder).unwrap();
        }
        let text = format!("file {n}\n").repeat(200);
        fs::write(folder.join(format!("{n}.txt")), text).unwrap();
    }
    git(&dir, &["init", "-q", "-b", "main"]);
    // What changed in the last 2 seconds is read again.
    std::thread::sleep(Duration::from_millis(2500));

    let make = |reason, now| checkpoints::make(&dir, reason, now).unwrap();
    let started = Instant::now();
    make(Reason::Asked, NOW);
    println!("the first checkpoint: {:.2?}", started.elapsed());
    let started = Instant::now();
    make(Reason::SessionStart, NOW + 1);
    println!("when a session starts: {:.2?}", started.elapsed());

    let same = takes("before a command, nothing changed", |n| {
        make(Reason::RiskyCommand, NOW + 10 + n);
    });
    let one = takes("before a command, one file changed", |n| {
        fs::write(dir.join("big/7/1400.txt"), format!("changed {n}\n")).unwrap();
        make(Reason::RiskyCommand, NOW + 20 + n);
    });
    let started = Instant::now();
    for n in 0..1000 {
        fs::write(dir.join(format!("new-{n}.txt")), format!("new {n}\n")).unwrap();
    }
    let wrote = started.elapsed();
    let started = Instant::now();
    make(Reason::RiskyCommand, NOW + 30);
    let took = started.elapsed();
    println!("before a command, 1,000 new files: {took:.2?} (writing them: {wrote:.2?})");

    assert!(same < Duration::from_secs(1), "nothing changed: {same:?}");
    assert!(one < Duration::from_secs(1), "one file changed: {one:?}");
}
