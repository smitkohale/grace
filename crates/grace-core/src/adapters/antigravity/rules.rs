//! Which rules Antigravity loads for a folder, and what keeps the others out,
//! from its own guide (`docs/plans/m9-antigravity-format.md`). Nobody has seen
//! it load them yet, so this only explains what a chat shows, and says what a
//! new one should get.

use crate::{manifest, resume};
use std::fs;
use std::path::Path;

/// How much of each file it reads.
const FILE_BYTES: usize = 24_000;
/// How much of them all together. Past it, the model gets a file's path only.
const ALL_TOKENS: usize = 20_000;
const NAMES: [&str; 2] = ["AGENTS.md", "GEMINI.md"];

struct File {
    name: String,
    text: String,
    /// Only offered to the model, which can leave it.
    offered: bool,
}

impl File {
    /// The part that's read.
    fn read(&self) -> &str {
        let mut end = self.text.len().min(FILE_BYTES);
        while !self.text.is_char_boundary(end) {
            end -= 1;
        }
        &self.text[..end]
    }
}

pub(crate) struct RuleFiles {
    files: Vec<File>,
    claude_md: Option<String>,
}

/// Why a rule isn't among what Antigravity loads, or should be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Why {
    TooLong(String),
    TooMuch,
    Offered(String),
    /// Antigravity doesn't read CLAUDE.md.
    InClaudeMd,
    NotThere,
    /// Its guide says that it loads this file.
    ShouldBe(String),
}

impl RuleFiles {
    /// `home` is `~/.gemini`. `agents` stands for the project's AGENTS.md once
    /// Grace has changed it.
    pub fn find(home: Option<&Path>, project: &Path, agents: Option<&str>) -> RuleFiles {
        let mut files = Vec::new();
        let mut add = |folder: &Path, name: &str| {
            let text = match agents.filter(|_| folder == project && name == NAMES[0]) {
                Some(planned) => Some(planned.to_string()),
                None => fs::read_to_string(folder.join(name)).ok(),
            };
            files.extend(text.map(|text| File {
                name: name.to_string(),
                text,
                offered: false,
            }));
        };
        if let Some(home) = home {
            NAMES
                .iter()
                .for_each(|name| add(&home.join("config"), name));
        }
        let above: Vec<&Path> = project.ancestors().collect();
        let root = above.iter().position(|folder| folder.join(".git").exists());
        let folders = &above[..=root.unwrap_or(0)];
        for folder in folders.iter().rev() {
            NAMES.iter().for_each(|name| add(folder, name));
        }
        for folder in folders.iter().rev() {
            files.extend(in_rules_folder(&folder.join(".agents").join("rules")));
        }
        RuleFiles {
            files,
            claude_md: fs::read_to_string(project.join("CLAUDE.md")).ok(),
        }
    }

    fn too_much(&self) -> bool {
        let sent = self.files.iter().filter(|file| !file.offered);
        sent.map(|file| resume::estimate_tokens(file.read()))
            .sum::<usize>()
            > ALL_TOKENS
    }

    pub fn loads(&self, rule: &str) -> bool {
        matches!(self.why_not(rule), Why::ShouldBe(_))
    }

    pub fn why_not(&self, rule: &str) -> Why {
        let holds = |text: &str| manifest::holds_rule(rule, text);
        let mut sent = self.files.iter().filter(|file| !file.offered);
        if let Some(file) = sent.clone().find(|file| holds(file.read())) {
            return match self.too_much() {
                true => Why::TooMuch,
                false => Why::ShouldBe(file.name.clone()),
            };
        }
        if let Some(file) = sent.find(|file| holds(&file.text)) {
            return Why::TooLong(file.name.clone());
        }
        let mut offered = self.files.iter().filter(|file| file.offered);
        if let Some(file) = offered.find(|file| holds(&file.text)) {
            return Why::Offered(file.name.clone());
        }
        match self.claude_md.as_deref().is_some_and(holds) {
            true => Why::InClaudeMd,
            false => Why::NotThere,
        }
    }
}

/// The rules in `.agents/rules`, by name.
fn in_rules_folder(folder: &Path) -> Vec<File> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut paths: Vec<_> = entries.map(|entry| entry.path()).collect();
    paths.retain(|path| path.extension() == Some("md".as_ref()));
    paths.sort();
    let file = |path: &std::path::PathBuf| {
        let text = fs::read_to_string(path).ok()?;
        let name = path.file_name()?.to_string_lossy();
        Some(File {
            name: format!(".agents/rules/{name}"),
            offered: is_offered(&text),
            text,
        })
    };
    paths.iter().filter_map(file).collect()
}

/// Whether the lines between `---` at its top say `trigger: model_decision`.
fn is_offered(text: &str) -> bool {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    lines.next().is_some_and(|line| line.trim_end() == "---")
        && lines
            .take_while(|line| line.trim_end() != "---")
            .filter_map(|line| line.split_once(':'))
            .any(|(key, value)| {
                let value = value.trim().trim_matches(['"', '\'']);
                (key.trim(), value) == ("trigger", "model_decision")
            })
}

impl Why {
    pub fn reason(&self) -> &'static str {
        match self {
            Why::TooLong(_) | Why::TooMuch => "too_long",
            Why::Offered(_) | Why::ShouldBe(_) => "file_not_loaded",
            Why::InClaudeMd | Why::NotThere => "agents_not_synced",
        }
    }

    /// The end of a sentence: why the rule `id` wasn't there.
    pub fn because(&self, id: &str) -> String {
        match self {
            Why::TooLong(file) => format!(
                "Antigravity reads the first 24,000 bytes of {file}, and {id} comes after them."
            ),
            Why::TooMuch => format!(
                "this project's rules files are longer than the 20,000 tokens that Antigravity gives its model, and {id} can be past them."
            ),
            Why::Offered(file) => {
                format!("{file}, where {id} is, leaves it to the model whether to read it.")
            }
            Why::InClaudeMd => format!("{id} is in CLAUDE.md, which Antigravity doesn't read."),
            Why::NotThere => format!("the files that Antigravity reads don't have {id}."),
            Why::ShouldBe(file) => {
                format!("{file} has {id} now, but it wasn't in what Antigravity sent its model.")
            }
        }
    }

    /// What the person can do about it, when Grace can't.
    pub fn advice(&self, id: &str) -> Option<String> {
        let what = match self {
            Why::TooLong(file) => format!("Move {id} nearer the top of {file}, or shorten it."),
            Why::TooMuch => "Shorten them, or move what isn't a rule elsewhere.".to_string(),
            Why::Offered(file) => format!("Take `trigger: model_decision` out of {file}."),
            _ => return None,
        };
        let mut because = self.because(id);
        because[..1].make_ascii_uppercase();
        Some(format!("{because} {what} Then start a new chat."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R1: &str = "Use pnpm, never npm.";

    fn project() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("repo/app");
        fs::create_dir_all(project.join(".agents/rules")).unwrap();
        fs::create_dir_all(dir.path().join("repo/.git")).unwrap();
        (dir, project)
    }

    #[test]
    fn looks_up_to_the_repositorys_root() {
        let (dir, project) = project();
        let why = || RuleFiles::find(None, &project, None).why_not(R1);
        fs::write(dir.path().join("AGENTS.md"), R1).unwrap();
        assert_eq!(why(), Why::NotThere, "above the repository");
        fs::write(project.join("CLAUDE.md"), R1).unwrap();
        assert_eq!(why(), Why::InClaudeMd);
        fs::write(dir.path().join("repo/GEMINI.md"), R1).unwrap();
        assert_eq!(why(), Why::ShouldBe("GEMINI.md".into()));
        let planned = RuleFiles::find(None, &project, Some(R1));
        assert!(planned.loads(R1));
    }

    #[test]
    fn a_rule_the_model_may_leave_doesnt_count() {
        let (_dir, project) = project();
        let file = project.join(".agents/rules/packages.md");
        fs::write(&file, format!("---\ntrigger: model_decision\n---\n{R1}")).unwrap();
        let why = || RuleFiles::find(None, &project, None).why_not(R1);
        assert_eq!(why(), Why::Offered(".agents/rules/packages.md".into()));
        fs::write(&file, format!("---\ntrigger: always_on\n---\n{R1}")).unwrap();
        assert_eq!(why(), Why::ShouldBe(".agents/rules/packages.md".into()));
    }

    #[test]
    fn knows_its_limits() {
        let (_dir, project) = project();
        let find = || RuleFiles::find(None, &project, None).why_not(R1);
        fs::write(project.join("AGENTS.md"), "é".repeat(12_000) + "\n" + R1).unwrap();
        assert_eq!(find(), Why::TooLong("AGENTS.md".into()));
        fs::write(project.join("AGENTS.md"), R1).unwrap();
        for n in 0..5 {
            let name = format!(".agents/rules/{n}.md");
            fs::write(project.join(name), "word ".repeat(4_500)).unwrap();
        }
        assert_eq!(find(), Why::TooMuch);
    }
}
