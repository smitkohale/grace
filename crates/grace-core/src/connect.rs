//! Connecting a project to Claude Code (M1): Grace's block in AGENTS.md, and
//! the `@AGENTS.md` line in CLAUDE.md so Claude Code loads it too. Each change
//! is planned and shown before anything is written (R12).

use crate::changes::Structural;
use crate::files;
use crate::keep::{self, BEGIN_PREFIX, Keep};
use anyhow::{Result, bail};
use serde::Serialize;
use std::path::Path;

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
    let claude = folder.join("CLAUDE.md");
    if let Some(text) = files::instructions(folder, "CLAUDE.md")?
        && let Some(after) = keep::with_agents_import(&text)
    {
        planned.push(PlannedChange {
            file: "CLAUDE.md".into(),
            path: claude.display().to_string(),
            summary: "Add @AGENTS.md to CLAUDE.md, so Claude Code also loads AGENTS.md".into(),
            before: Some(text),
            after,
            optional: true,
            structural: Some(Structural::RemoveLine("@AGENTS.md".into())),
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
