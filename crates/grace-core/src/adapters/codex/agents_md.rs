//! Which of a project's rules Codex would load (spec §7.6), from the files as
//! they are now.
//!
//! Codex reads them once, when a chat starts. From the project's root down to
//! the chat's folder it takes one file each: the first there is of
//! `AGENTS.override.md`, `AGENTS.md`, and the names in its own settings. It
//! stops at a limit that they share, and in a folder that's marked as not
//! trusted it reads none. It never reads CLAUDE.md. Verified against Codex's
//! own code (0.180).

use crate::{files, manifest, paths};
use std::fs;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item};

const OVERRIDE: &str = "AGENTS.override.md";
const AGENTS: &str = "AGENTS.md";
/// How much of them Codex reads, unless its settings say otherwise.
const LIMIT: usize = 32 * 1024;

/// Why Codex doesn't load a rule that's in the project's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    NotTrusted,
    /// The rule is in AGENTS.md, with an AGENTS.override.md beside it.
    Override,
    /// It comes after this many bytes.
    OverLimit(usize),
    OnlyInClaude,
}

impl Why {
    pub fn reason(self) -> &'static str {
        match self {
            Why::NotTrusted => "not_trusted",
            Why::Override => "agents_override",
            Why::OverLimit(_) => "over_limit",
            Why::OnlyInClaude => "only_in_claude",
        }
    }

    /// The rest of "R1 never reached it: ".
    pub fn because(self, id: &str) -> String {
        match self {
            Why::NotTrusted => {
                "this folder is marked as not trusted in Codex, so Codex doesn't load AGENTS.md here."
                    .to_string()
            }
            Why::Override => {
                format!("Codex loads {OVERRIDE} instead of AGENTS.md, where {id} is kept.")
            }
            Why::OverLimit(0) => {
                "Codex's settings say to load nothing of AGENTS.md (project_doc_max_bytes = 0)."
                    .to_string()
            }
            Why::OverLimit(limit) => format!(
                "Codex reads the first {} of AGENTS.md, and {id} comes after that.",
                size(limit)
            ),
            Why::OnlyInClaude => "it's in CLAUDE.md, which Codex doesn't read.".to_string(),
        }
    }

    /// Whether these sentences name the rule. The others go for every rule.
    pub fn names_the_rule(self) -> bool {
        matches!(self, Why::Override | Why::OverLimit(1..))
    }

    /// Why, and what the person can do about it. `None` when adding the rule
    /// to AGENTS.md is enough.
    pub fn advice(self, id: &str) -> Option<String> {
        Some(format!("{} Then start a new chat.", self.remedy(id)?))
    }

    /// [`Why::advice`] before there's a chat.
    pub fn remedy(self, id: &str) -> Option<String> {
        let what = match self {
            Why::NotTrusted => {
                "If you trust what's in this folder, mark it as trusted in Codex's settings."
                    .to_string()
            }
            Why::Override => format!(
                "Copy {id} into {OVERRIDE}, or delete that file if you don't need it any more."
            ),
            Why::OverLimit(0) => {
                "To give Codex your rules, take that line out of its settings.".to_string()
            }
            Why::OverLimit(limit) => format!(
                "Move Grace's block to the top of AGENTS.md, or shorten the file to under {}.",
                size(limit)
            ),
            Why::OnlyInClaude => return None,
        };
        let mut because = self.because(id);
        because[..1].make_ascii_uppercase();
        Some(format!("{because} {what}"))
    }
}

fn size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        _ => format!("{} KB", bytes / 1024),
    }
}

/// Codex's own folder, from where one of its session files is.
pub(crate) fn home_of(session_file: &Path) -> Option<&Path> {
    let holds_sessions = |folder: &&Path| {
        let name = folder.file_name().unwrap_or_default();
        name == "sessions" || name == "archived_sessions"
    };
    session_file.ancestors().find(holds_sessions)?.parent()
}

/// What Codex would load for a chat in a folder.
pub(crate) struct AgentsMd {
    trusted: bool,
    limit: usize,
    /// The project's root first.
    folders: Vec<Folder>,
}

struct Folder {
    path: PathBuf,
    /// The file Codex takes here: its name, its text, and how many of its
    /// bytes Codex reads.
    file: Option<(String, Vec<u8>, usize)>,
    /// The AGENTS.md beside an AGENTS.override.md.
    hidden: Option<Vec<u8>>,
}

impl AgentsMd {
    /// `codex_home` is Codex's own folder, for its settings. `planned` is what
    /// the folder's AGENTS.md is about to say, if that's going to change.
    pub fn find(codex_home: Option<&Path>, folder: &Path, planned: Option<&str>) -> AgentsMd {
        let settings = codex_home
            .and_then(|home| fs::read_to_string(home.join("config.toml")).ok())
            .and_then(|text| text.parse::<DocumentMut>().ok())
            .unwrap_or_default();
        let names = |key: &str| -> Option<Vec<String>> {
            let names = settings.get(key)?.as_array()?.iter();
            Some(
                names
                    .filter_map(|name| Some(name.as_str()?.to_string()))
                    .collect(),
            )
        };
        let limit = settings
            .get("project_doc_max_bytes")
            .and_then(Item::as_integer);
        let limit = limit.map_or(LIMIT, |limit| usize::try_from(limit).unwrap_or(0));
        let markers = names("project_root_markers").unwrap_or_else(|| vec![".git".to_string()]);
        let mut candidates = vec![OVERRIDE.to_string(), AGENTS.to_string()];
        candidates.extend(names("project_doc_fallback_filenames").unwrap_or_default());

        let is_root = |folder: &&Path| markers.iter().any(|marker| marks(folder, marker));
        let root = folder.ancestors().find(is_root).unwrap_or(folder);
        let mut folders: Vec<PathBuf> = folder
            .ancestors()
            .take_while(|above| above.starts_with(root))
            .map(Path::to_path_buf)
            .collect();
        folders.reverse();
        let read = |file: PathBuf| match planned {
            Some(text) if file == folder.join(AGENTS) => Some(text.as_bytes().to_vec()),
            _ if file.is_file() => Some(files::bytes(&file).ok().flatten().unwrap_or_default()),
            _ => None,
        };
        let mut left = limit;
        let folders = folders.into_iter().map(|path| {
            let mut files = candidates
                .iter()
                .filter_map(|name| Some((name, read(path.join(name))?)));
            let file = files.next().map(|(name, text)| {
                // A file with nothing in it doesn't count.
                let used = match String::from_utf8_lossy(&text).trim().is_empty() {
                    true => 0,
                    false => text.len().min(left),
                };
                left -= used;
                (name.clone(), text, used)
            });
            let overridden = file.as_ref().is_some_and(|(name, ..)| name == OVERRIDE);
            let hidden = overridden.then(|| read(path.join(AGENTS))).flatten();
            Folder { path, file, hidden }
        });
        AgentsMd {
            trusted: trusted(settings.get("projects"), &[folder, root]),
            limit,
            folders: folders.collect(),
        }
    }

    /// Whether a rule would load.
    pub fn loads(&self, rule: &str) -> bool {
        self.trusted && self.reads(rule)
    }

    fn files(&self) -> impl Iterator<Item = &(String, Vec<u8>, usize)> {
        self.folders
            .iter()
            .filter_map(|folder| folder.file.as_ref())
    }

    /// Whether a rule is in the part of the files that Codex reads.
    fn reads(&self, rule: &str) -> bool {
        self.files()
            .any(|(_, text, used)| holds(rule, &text[..*used]))
    }

    /// Why a rule that's in the project's files wouldn't load. `None` when it
    /// would, and when it isn't in them. `loaded` says that Codex did load
    /// some, so the folder was trusted.
    pub fn why_not(&self, rule: &str, loaded: bool) -> Option<Why> {
        let on_disk = |path: PathBuf| {
            let text = files::bytes(&path).ok().flatten();
            text.is_some_and(|text| holds(rule, &text))
        };
        if !self.trusted && !loaded {
            return Some(Why::NotTrusted);
        }
        if self.reads(rule) {
            return None;
        }
        let mut hidden = self
            .folders
            .iter()
            .filter_map(|folder| folder.hidden.as_ref());
        if hidden.any(|text| holds(rule, text)) {
            return Some(Why::Override);
        }
        if self.files().any(|(_, text, _)| holds(rule, text)) {
            return Some(Why::OverLimit(self.limit));
        }
        let in_claude = |folder: &Folder| on_disk(folder.path.join("CLAUDE.md"));
        self.folders
            .iter()
            .any(in_claude)
            .then_some(Why::OnlyInClaude)
    }
}

fn holds(rule: &str, text: &[u8]) -> bool {
    manifest::holds_rule(rule, &String::from_utf8_lossy(text))
}

/// Whether `marker` makes `folder` a project's root. A `.git` folder needs
/// something in it.
fn marks(folder: &Path, marker: &str) -> bool {
    let path = folder.join(marker);
    path.exists() && (marker != ".git" || path.is_file() || path.join("HEAD").exists())
}

/// Whether Codex trusts the first of these folders that its settings name.
/// One they don't name counts as trusted, since Codex asks about it.
fn trusted(projects: Option<&Item>, folders: &[&Path]) -> bool {
    let Some(projects) = projects.and_then(Item::as_table_like) else {
        return true;
    };
    let level = |folder: &Path| {
        let full = folder
            .canonicalize()
            .unwrap_or_else(|_| folder.to_path_buf());
        [full.as_path(), folder].into_iter().find_map(|folder| {
            let key = paths::folder_key(&folder.to_string_lossy());
            let mut known = projects.iter();
            let (_, project) = known.find(|(path, _)| paths::folder_key(path) == key)?;
            project.get("trust_level")?.as_str()
        })
    };
    folders.iter().find_map(|folder| level(folder)) != Some("untrusted")
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "Use pnpm, never npm.";

    /// A Git project in `shop`, with a folder `ui` in it, and Codex's own
    /// folder beside it.
    struct Setup {
        dir: tempfile::TempDir,
    }

    impl Setup {
        fn new() -> Setup {
            let dir = tempfile::tempdir().unwrap();
            let s = Setup { dir };
            s.write("shop/.git/HEAD", "ref: refs/heads/main");
            s.write("shop/ui/App.tsx", "");
            s
        }

        fn at(&self, path: &str) -> PathBuf {
            self.dir.path().join(path)
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.at(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn settings(&self, text: &str) {
            self.write("codex/config.toml", text);
        }

        /// What keeps the rule out of a chat in `folder`.
        fn why_not(&self, folder: &str) -> Option<Why> {
            let home = self.at("codex");
            AgentsMd::find(Some(&home), &self.at(folder), None).why_not(RULE, false)
        }
    }

    #[test]
    fn reads_from_the_projects_root_down() {
        let s = Setup::new();
        s.write("AGENTS.md", RULE);
        s.write("shop/CLAUDE.md", RULE);
        assert_eq!(s.why_not("shop/ui"), Some(Why::OnlyInClaude));
        s.write("shop/AGENTS.md", RULE);
        assert_eq!(s.why_not("shop/ui"), None);
        // An override hides the AGENTS.md beside it, not the ones above.
        s.write("shop/ui/AGENTS.override.md", "Only tests today.");
        assert_eq!(s.why_not("shop/ui"), None);
        fs::remove_file(s.at("shop/ui/AGENTS.override.md")).unwrap();

        // An empty `.git` makes no project, so it's only the chat's own folder.
        fs::remove_file(s.at("shop/.git/HEAD")).unwrap();
        s.write("shop/ui/CLAUDE.md", RULE);
        assert_eq!(s.why_not("shop/ui"), Some(Why::OnlyInClaude));
        s.write("shop/package.json", "{}");
        s.settings("project_root_markers = [\"package.json\"]");
        assert_eq!(s.why_not("shop/ui"), None);
    }

    #[test]
    fn all_files_share_one_limit() {
        let s = Setup::new();
        s.settings("project_doc_max_bytes = 100");
        s.write("shop/AGENTS.md", &"a".repeat(90));
        s.write("shop/ui/AGENTS.md", RULE);
        assert_eq!(s.why_not("shop/ui"), Some(Why::OverLimit(100)));
        // A file with only spaces takes up nothing.
        s.write("shop/AGENTS.md", &" ".repeat(90));
        assert_eq!(s.why_not("shop/ui"), None);
        s.settings("project_doc_max_bytes = 0");
        let off = s.why_not("shop/ui").unwrap();
        assert_eq!(
            off.advice("R1").unwrap(),
            "Codex's settings say to load nothing of AGENTS.md (project_doc_max_bytes = 0). To give Codex your rules, take that line out of its settings. Then start a new chat."
        );
    }

    #[test]
    fn other_names_count_where_there_is_no_agents_md() {
        let s = Setup::new();
        s.write("shop/TEAM.md", RULE);
        s.settings("project_doc_max_bytes = 5\nproject_doc_fallback_filenames = [\"TEAM.md\"]");
        assert_eq!(s.why_not("shop"), Some(Why::OverLimit(5)));
        s.write("shop/AGENTS.md", "# Shop");
        assert_eq!(s.why_not("shop"), None, "Codex skips TEAM.md now");
    }

    #[test]
    fn trust_goes_by_the_folder_and_then_the_project() {
        let s = Setup::new();
        s.write("shop/AGENTS.md", RULE);
        assert_eq!(s.why_not("shop/ui"), None, "Codex asks about a new one");
        let level = |folder: &str, level: &str| {
            let folder = s.at(folder).display().to_string();
            format!("[projects.'{folder}']\ntrust_level = \"{level}\"\n")
        };
        let project = level("shop", "untrusted");
        s.settings(&project);
        assert_eq!(s.why_not("shop/ui"), Some(Why::NotTrusted));
        s.settings(&(project + &level("shop/ui", "trusted")));
        assert_eq!(s.why_not("shop/ui"), None);
        s.settings("[projects");
        assert_eq!(s.why_not("shop/ui"), None, "settings nobody can read");
    }

    /// What Grace is about to write counts as written.
    #[test]
    fn can_look_ahead() {
        let s = Setup::new();
        let (home, shop) = (s.at("codex"), s.at("shop"));
        s.write("shop/CLAUDE.md", RULE);
        s.write("shop/AGENTS.md", "# Shop");
        let after =
            |text: &str| AgentsMd::find(Some(&home), &shop, Some(text)).why_not(RULE, false);
        assert_eq!(after("# Shop"), Some(Why::OnlyInClaude));
        assert_eq!(after(RULE), None);
        s.write("shop/AGENTS.override.md", "Only tests today.");
        assert_eq!(after(RULE), Some(Why::Override));
    }

    #[test]
    fn finds_codexs_own_folder() {
        let home = Path::new("/home/me/.codex");
        for file in [
            "sessions/2026/12/29/rollout-x.jsonl",
            "archived_sessions/rollout-x.jsonl",
        ] {
            assert_eq!(home_of(&home.join(file)), Some(home));
        }
        assert_eq!(home_of(Path::new("/tmp/rollout-x.jsonl")), None);
    }
}
