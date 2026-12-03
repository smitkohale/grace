//! Every file Grace writes outside `~/.grace` is recorded here with a backup,
//! so it can be undone from the same place (spec §4 principle 1, §9; R12).
//! Undo restores the exact bytes, and refuses when the file changed since
//! Grace wrote it, so it never overwrites someone's later edits.

use crate::fingerprint::fnv1a64;
use crate::store::Store;
use crate::timefmt;
use anyhow::{Context, Result, bail};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub id: i64,
    pub made_at: String,
    pub path: String,
    /// What Grace did, in plain words ("Added a rules block to AGENTS.md").
    pub summary: String,
    /// True when Grace created the file, so undo deletes it.
    pub created_file: bool,
    pub undone_at: Option<String>,
}

/// Writes `contents` to `path`, keeping a backup of what was there. Returns
/// `None`, and writes nothing, when the file already holds exactly this.
pub fn write_file(
    store: &mut Store,
    grace_home: &Path,
    path: &Path,
    contents: &str,
    summary: &str,
) -> Result<Option<Change>> {
    let before = read_if_present(path)?;
    if before.as_deref() == Some(contents.as_bytes()) {
        return Ok(None);
    }
    let made_at = timefmt::now_rfc3339();
    let backup = match &before {
        Some(bytes) => {
            let dir = grace_home.join("backups");
            std::fs::create_dir_all(&dir)
                .with_context(|| format!("couldn't create {}", dir.display()))?;
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".into());
            let file = dir.join(format!("{}-{name}", timefmt::now_ms()));
            std::fs::write(&file, bytes).with_context(|| {
                format!("couldn't back up {} to {}", path.display(), file.display())
            })?;
            Some(file)
        }
        None => None,
    };
    replace(path, contents.as_bytes())?;
    let path_text = path.display().to_string();
    let backup_text = backup.as_ref().map(|b| b.display().to_string());
    store.conn().execute(
        "INSERT INTO changes (made_at, path, summary, backup, after_hash) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![made_at, path_text, summary, backup_text, fnv1a64(contents.as_bytes())],
    )?;
    let id = store.conn().last_insert_rowid();
    Ok(Some(Change {
        id,
        made_at,
        path: path_text,
        summary: summary.to_string(),
        created_file: before.is_none(),
        undone_at: None,
    }))
}

/// made_at, path, summary, backup, after_hash, undone_at
type StoredChange = (
    String,
    String,
    String,
    Option<String>,
    String,
    Option<String>,
);

/// Puts the file back the way it was before change `id`.
pub fn undo(store: &mut Store, id: i64) -> Result<Change> {
    let row: Option<StoredChange> = store
        .conn()
        .query_row(
            "SELECT made_at, path, summary, backup, after_hash, undone_at FROM changes WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    let Some((made_at, path_text, summary, backup, after_hash, undone_at)) = row else {
        bail!("There's no change {id}. Run `grace changes` to see what Grace changed.");
    };
    if undone_at.is_some() {
        bail!("Change {id} was already undone.");
    }
    let path = PathBuf::from(&path_text);
    let current = read_if_present(&path)?;
    if current.as_deref().map(fnv1a64).as_deref() != Some(after_hash.as_str()) {
        let file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or(path_text.clone());
        let saved = backup
            .as_deref()
            .map(|b| format!(" The copy from before is at {b}."))
            .unwrap_or_default();
        bail!(
            "{file} changed after Grace edited it, so Grace won't overwrite it. Your edits are safe.{saved}"
        );
    }
    match &backup {
        Some(file) => {
            let bytes = std::fs::read(file)
                .with_context(|| format!("couldn't read the backup at {file}"))?;
            replace(&path, &bytes)?;
        }
        None => std::fs::remove_file(&path)
            .with_context(|| format!("couldn't remove {}", path.display()))?,
    }
    let now = timefmt::now_rfc3339();
    store.conn().execute(
        "UPDATE changes SET undone_at = ?1 WHERE id = ?2",
        params![now, id],
    )?;
    Ok(Change {
        id,
        made_at,
        path: path_text,
        summary,
        created_file: backup.is_none(),
        undone_at: Some(now),
    })
}

/// Every change, newest first.
pub fn list(store: &Store) -> Result<Vec<Change>> {
    let mut statement = store.conn().prepare(
        "SELECT id, made_at, path, summary, backup, undone_at FROM changes ORDER BY id DESC",
    )?;
    let rows = statement.query_map([], |r| {
        Ok(Change {
            id: r.get(0)?,
            made_at: r.get(1)?,
            path: r.get(2)?,
            summary: r.get(3)?,
            created_file: r.get::<_, Option<String>>(4)?.is_none(),
            undone_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

fn read_if_present(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("couldn't read {}", path.display())),
    }
}

/// Writes through a temporary file in the same folder, so a crash never
/// leaves a half-written file behind.
fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = path.with_file_name(format!(".{name}.grace-tmp"));
    std::fs::write(&temp, bytes).with_context(|| format!("couldn't write {}", temp.display()))?;
    std::fs::rename(&temp, path).with_context(|| format!("couldn't save {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Setup {
        _dir: tempfile::TempDir,
        store: Store,
        grace_home: PathBuf,
        project: PathBuf,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let grace_home = dir.path().join("grace home");
        let project = dir.path().join("Maple & Moss");
        std::fs::create_dir_all(&project).unwrap();
        Setup {
            store: Store::open_in_memory().unwrap(),
            grace_home,
            project,
            _dir: dir,
        }
    }

    #[test]
    fn undo_restores_the_exact_bytes() {
        let mut s = setup();
        let path = s.project.join("AGENTS.md");
        let original = b"# Agents\r\n\r\nBe kind.  \r\n".to_vec();
        std::fs::write(&path, &original).unwrap();

        let change = write_file(
            &mut s.store,
            &s.grace_home,
            &path,
            "# Agents\r\nNew\r\n",
            "Added a rules block to AGENTS.md",
        )
        .unwrap()
        .expect("the file changed");
        assert!(!change.created_file);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# Agents\r\nNew\r\n"
        );

        let undone = undo(&mut s.store, change.id).unwrap();
        assert!(undone.undone_at.is_some());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn undoing_a_created_file_removes_it() {
        let mut s = setup();
        let path = s.project.join("AGENTS.md");
        let change = write_file(
            &mut s.store,
            &s.grace_home,
            &path,
            "rules\n",
            "Created AGENTS.md",
        )
        .unwrap()
        .unwrap();
        assert!(change.created_file);
        undo(&mut s.store, change.id).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn undo_refuses_when_the_file_changed_since() {
        let mut s = setup();
        let path = s.project.join("AGENTS.md");
        std::fs::write(&path, "old\n").unwrap();
        let change = write_file(&mut s.store, &s.grace_home, &path, "grace\n", "Edited")
            .unwrap()
            .unwrap();
        std::fs::write(&path, "grace\nand my own edit\n").unwrap();

        let err = undo(&mut s.store, change.id).unwrap_err();
        assert!(err.to_string().contains("changed after Grace"), "{err}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "grace\nand my own edit\n"
        );
    }

    #[test]
    fn undo_happens_once() {
        let mut s = setup();
        let path = s.project.join("AGENTS.md");
        let change = write_file(&mut s.store, &s.grace_home, &path, "x\n", "Created")
            .unwrap()
            .unwrap();
        undo(&mut s.store, change.id).unwrap();
        let err = undo(&mut s.store, change.id).unwrap_err();
        assert!(err.to_string().contains("already undone"), "{err}");
        assert!(undo(&mut s.store, 999).is_err());
    }

    #[test]
    fn writing_the_same_text_records_nothing() {
        let mut s = setup();
        let path = s.project.join("AGENTS.md");
        std::fs::write(&path, "same\n").unwrap();
        assert!(
            write_file(&mut s.store, &s.grace_home, &path, "same\n", "Edited")
                .unwrap()
                .is_none()
        );
        assert!(list(&s.store).unwrap().is_empty());
    }

    #[test]
    fn lists_changes_newest_first() {
        let mut s = setup();
        let first = s.project.join("AGENTS.md");
        let second = s.project.join("CLAUDE.md");
        write_file(&mut s.store, &s.grace_home, &first, "a\n", "First").unwrap();
        write_file(&mut s.store, &s.grace_home, &second, "b\n", "Second").unwrap();
        let summaries: Vec<String> = list(&s.store)
            .unwrap()
            .into_iter()
            .map(|c| c.summary)
            .collect();
        assert_eq!(summaries, ["Second", "First"]);
    }
}
