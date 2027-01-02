//! Connecting a project to Claude Code (M1): Grace's block in AGENTS.md, and
//! the `@AGENTS.md` line in CLAUDE.md so Claude Code loads it too. Each change
//! is planned and shown before anything is written (R12).

use crate::changes::Structural;
use crate::files;
use crate::keep::{self, BEGIN_PREFIX, CLAUDE_FILES, Keep};
use anyhow::{Result, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// One file Grace would change, shown before anything is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedChange {
    /// The file's name, such as `AGENTS.md`; the person picks changes by it.
    pub file: String,
    pub path: String,
    pub summary: String,
    /// The file as it is now; `None` when Grace would create it.
    pub before: Option<String>,
    pub after: String,
    /// The person can leave this change out.
    pub optional: bool,
    /// How undo takes out just Grace's part if the file changes later.
    #[serde(skip)]
    pub structural: Option<Structural>,
}

/// What connecting the project would change; empty once it's connected.
pub fn planned(folder: &Path) -> Result<Vec<PlannedChange>> {
    let Some(keep) = Keep::load(folder)? else {
        bail!("Set up rules for this project first.");
    };
    let rules = keep.rules()?;
    let decisions = keep.decisions()?;
    let mut planned = Vec::new();
    let agents = folder.join("AGENTS.md");
    let current = files::instructions(folder, "AGENTS.md")?;
    let after = keep::apply_block(current.as_deref(), &rules, &decisions)?;
    if current.as_deref() != Some(after.as_str()) {
        let structural = agents_undo(current.as_deref());
        let verb = if current
            .as_deref()
            .is_some_and(|text| text.contains(BEGIN_PREFIX))
        {
            "Update"
        } else {
            "Add"
        };
        planned.push(PlannedChange {
            file: "AGENTS.md".into(),
            path: agents.display().to_string(),
            summary: format!(
                "{verb} a rules block with {} {} to AGENTS.md",
                rules.len(),
                if rules.len() == 1 { "rule" } else { "rules" },
            ),
            before: current,
            after,
            optional: true,
            structural: Some(structural),
        });
    }
    planned.extend(import_line(folder)?);
    Ok(planned)
}

/// The line that makes a CLAUDE.md of the project import AGENTS.md, in the first
/// one there is. `None` when one imports it already or is the same file, and
/// without any: then Claude Code loads AGENTS.md by itself.
fn import_line(folder: &Path) -> Result<Option<PlannedChange>> {
    if keep::claude_is_agents(folder) {
        return Ok(None);
    }
    let mut planned = None;
    for (file, import) in CLAUDE_FILES {
        let Some(text) = files::instructions(folder, file)? else {
            continue;
        };
        let Some(after) = keep::with_import(&text, import) else {
            return Ok(None);
        };
        planned.get_or_insert_with(|| PlannedChange {
            file: file.into(),
            path: folder
                .join(PathBuf::from_iter(file.split('/')))
                .display()
                .to_string(),
            summary: format!("Add {import} to {file}, so Claude Code also loads AGENTS.md"),
            before: Some(text),
            after,
            optional: true,
            structural: Some(Structural::RemoveLine(import.into())),
        });
    }
    Ok(planned)
}

/// How undo treats Grace's block in AGENTS.md, from the file before the
/// change: taken out when the change added it, or written again from
/// keep.toml when it was there already.
pub(crate) fn agents_undo(current: Option<&str>) -> Structural {
    if current.is_some_and(|text| text.contains(BEGIN_PREFIX)) {
        Structural::RenderBlock
    } else {
        Structural::RemoveBlock
    }
}
