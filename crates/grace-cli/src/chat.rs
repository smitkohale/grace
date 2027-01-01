//! `grace chat`: Ask Grace from the terminal (spec §8.6). One question, or a
//! conversation when none is given.

use crate::left_off;
use anyhow::Result;
use grace_core::chat::{self, Change, ChangeKind, Message, Preview, State};
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::keys;
use grace_core::search::Found;
use grace_core::store::Store;
use std::io::{BufRead, IsTerminal, Write};

struct Chat {
    store: Store,
    config: Config,
    env: DiscoveryEnv,
    /// The project asked about. `None` means all of them.
    project: Option<String>,
}

pub fn run(
    question: Option<String>,
    project: Option<String>,
    all: bool,
    no_scan: bool,
) -> Result<()> {
    let store = left_off::store(no_scan)?;
    let env = DiscoveryEnv::from_system();
    let config = Config::load(&env.grace_home)?;
    let project = match all {
        true => None,
        false => Some(left_off::project_for(&store, project)?),
    };
    let about = project.as_ref().map_or("all your projects", |p| &p.name);
    let chat = Chat {
        project: project.as_ref().map(|project| project.path.clone()),
        store,
        config,
        env,
    };
    if let Some(question) = question {
        return chat.ask(&question);
    }
    println!("Ask me about {about}. An empty line ends the chat.");
    while let Some(question) = line("\nYou: ")? {
        if question.is_empty() {
            break;
        }
        // One question that goes wrong doesn't end the chat.
        if let Err(err) = chat.ask(&question) {
            println!("{err:#}");
        }
    }
    Ok(())
}

impl Chat {
    fn ask(&self, question: &str) -> Result<()> {
        let project = self.project.as_deref();
        let mut message = chat::ask(&self.store, &self.config, &self.env.home, project, question)?;
        println!();
        if message.state == State::Ready {
            let preview = message.preview.as_ref().expect("a ready question has one");
            if preview.cloud && !agreed(preview)? {
                chat::cancel(&self.store, message.id)?;
                println!("Not sent.\n");
                print!("{}", found(&message));
                return Ok(());
            }
            message = self.answer(message.id)?;
        }
        if let (true, Some(answer)) = (message.by_grace, &message.answer) {
            println!("{}", plain(answer));
        }
        if let Some(trouble) = &message.trouble {
            println!("{}\n", plain(trouble));
        }
        print!("{}", found(&message));
        if message.by_grace {
            return Ok(());
        }
        for (at, change) in message.changes.iter().enumerate() {
            if yes(&format!("\n{} [y/N] ", in_words(change)))? {
                chat::set_change(&self.store, message.id, at, true)?;
                println!("Done.");
            }
        }
        Ok(())
    }

    /// Prints the answer as it comes.
    fn answer(&self, id: i64) -> Result<Message> {
        let mut out = std::io::stdout();
        let message = chat::send(&self.store, keys::here(), id, &mut |piece| {
            write!(out, "{}", plain(piece))
                .and_then(|()| out.flush())
                .is_ok()
        })?;
        if message.answer.is_some() {
            let model = message.model.as_deref().unwrap_or("the AI");
            println!("\n(model opinion, from {model})");
            if message.cut {
                println!("(The answer was cut off.)");
            } else if message.cited.is_empty() && !message.notes.is_empty() {
                println!("(It names no source, so check it against what I found.)");
            }
            println!();
        }
        Ok(message)
    }
}

/// Shows exactly what goes out, and asks.
fn agreed(preview: &Preview) -> Result<bool> {
    println!("Going to {} (cloud), at {}:\n", preview.to, preview.address);
    println!("{}\n", plain(&preview.body));
    let hidden = match preview.hidden {
        0 => "nothing had to be hidden".into(),
        1 => "1 secret or address hidden".into(),
        n => format!("{n} secrets or addresses hidden"),
    };
    let before = match preview.earlier {
        0 => "",
        _ => "what was said just before it, ",
    };
    println!(
        "Your question, {before}{} of my notes, {hidden}.",
        preview.notes
    );
    if let Some(note) = preview.note {
        println!("{note}");
    }
    yes("Send it? [y/N] ")
}

fn found(message: &Message) -> String {
    if message.notes.is_empty() {
        return match message.by_grace {
            true => String::new(),
            false => {
                "I found nothing about that in your sessions, tasks, rules or decisions.\n".into()
            }
        };
    }
    let mut out = String::from("What I found\n");
    for (at, note) in message.notes.iter().enumerate() {
        out += &format!(
            "[{}] {}\n    {}\n",
            at + 1,
            plain(&chat::heading(note)),
            plain(&note.text)
        );
        if let Some(place) = place(note) {
            out += &format!("    {}\n", plain(&place));
        }
    }
    out
}

/// Where a note is: its file and line, or the command that shows it.
fn place(note: &Found) -> Option<String> {
    match (&note.file, note.line_no) {
        (Some(file), Some(line)) => Some(format!("{file}:{line}")),
        (Some(file), None) => Some(file.clone()),
        _ => None,
    }
}

fn in_words(change: &Change) -> String {
    let (text, project) = (plain(&change.text), plain(&change.project_name));
    match change.kind {
        ChangeKind::Add => format!("Add a task to {project}: “{text}”?"),
        ChangeKind::Finish => format!("Mark “{text}” as done in {project}?"),
        ChangeKind::Reword => format!(
            "Change “{}” to “{text}” in {project}?",
            plain(change.from.as_deref().unwrap_or_default())
        ),
    }
}

/// Without characters that could move the cursor or change the terminal:
/// some of this text was written by strangers.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect()
}

/// Whether the person says yes. Nobody there to ask means no.
pub(crate) fn yes(ask: &str) -> Result<bool> {
    let answer = line(ask)?.unwrap_or_default().to_lowercase();
    Ok(matches!(answer.as_str(), "y" | "yes"))
}

/// A line the person types. `None` when there's nobody to ask.
fn line(ask: &str) -> Result<Option<String>> {
    print!("{ask}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line)?;
    if read == 0 || !std::io::stdin().is_terminal() {
        println!();
    }
    Ok((read > 0).then(|| line.trim().to_string()))
}
