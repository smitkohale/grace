//! Antigravity's databases, read from a copy.
//!
//! A chat in use keeps its newest steps in the `-wal` file beside it, and
//! SQLite can write to both, and to a third file, even for someone who only
//! reads. So Grace copies the two into a folder of her own that only the
//! person can open, reads them there, and deletes the folder straight after.

use super::super::parser::refuse_credentials;
use crate::timefmt;
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::sleep;
use std::time::{Duration, SystemTime};

/// What a database starts with.
const MAGIC: &[u8] = b"SQLite format 3\0";
/// Where the version its owner gave it is.
const VERSION_AT: usize = 60;
const HEADER: usize = 100;
/// The start of a `-wal` file, which is another one each time it starts over.
const WAL_HEADER: usize = 32;
/// Far more than any chat takes.
const MAX_BYTES: u64 = 4 << 30;
/// The most that one field of one row may hold.
pub(super) const MAX_BLOB: i64 = 32 << 20;

const FOLDER: &str = "grace-antigravity-";
const TRIES: u32 = 5;
const BETWEEN_TRIES: Duration = Duration::from_millis(40);
/// How old a copy is when whoever made it must be gone.
const LEFT_BEHIND: Duration = Duration::from_secs(3600);

/// Whether some of a database is still in its `-wal`.
pub(super) fn is_in_use(path: &Path) -> bool {
    fs::metadata(wal_of(path)).is_ok_and(|wal| wal.len() > WAL_HEADER as u64)
}

/// The version in a database's own header, as far as it's one at all. While
/// it's in use, a newer one can be in the `-wal`.
pub(super) fn version_of(path: &Path) -> Option<u32> {
    let header = start_of(path, HEADER).ok()??;
    let version = header.get(VERSION_AT..VERSION_AT + 4)?;
    header
        .starts_with(MAGIC)
        .then(|| u32::from_be_bytes([version[0], version[1], version[2], version[3]]))
}

/// The file that holds a database's newest pages.
pub(super) fn wal_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push("-wal");
    name.into()
}

/// A copy of a database, there for as long as this is.
pub(super) struct Snapshot {
    // Closed before its folder goes.
    pub conn: Connection,
    _folder: Folder,
}

impl Snapshot {
    pub fn of(path: &Path) -> Result<Snapshot> {
        refuse_credentials(path)?;
        let folder = Folder::new()?;
        let copy = folder.0.join("chat.db");
        copy_whole(path, &copy)?;
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(&copy, flags)
            .with_context(|| format!("couldn't open a copy of {}", path.display()))?;
        // The database can hold views and defaults of its own.
        conn.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")
            .with_context(|| format!("{} isn't a database that Grace can read", path.display()))?;
        Ok(Snapshot {
            conn,
            _folder: folder,
        })
    }

    pub fn version(&self) -> Result<u32> {
        let version = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
        Ok(version)
    }

    /// Whether it has a real table by this name.
    pub fn has_table(&self, name: &str) -> Result<bool> {
        let found = self.conn.query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1 AND sql NOT LIKE 'CREATE VIRTUAL%'",
            [name],
            |_| Ok(()),
        );
        Ok(found.optional()?.is_some())
    }
}

/// Copies a database and its `-wal`. What comes out is the database as it was
/// at one moment: SQLite keeps every new page in the `-wal` until it starts
/// that file over, and then Grace tries again.
fn copy_whole(path: &Path, to: &Path) -> Result<()> {
    let wal = wal_of(path);
    let journal = path.with_extension("db-journal");
    for attempt in 0..TRIES {
        if attempt > 0 {
            sleep(BETWEEN_TRIES * attempt);
        }
        // Someone is in the middle of a change, the old-fashioned way.
        if fs::metadata(&journal).is_ok_and(|file| file.len() > 0) {
            continue;
        }
        let before = Moment::of(path, &wal)?;
        copy_file(path, to)?;
        let copied = wal_of(to);
        match before.wal {
            Some(_) => copy_file(&wal, &copied)?,
            None => match fs::remove_file(&copied) {
                Err(err) if err.kind() != ErrorKind::NotFound => return Err(err.into()),
                _ => {}
            },
        }
        if before.still_holds(&Moment::of(path, &wal)?) {
            return Ok(());
        }
    }
    bail!(
        "{} was changing all the time. Grace tries again with the next check",
        path.display()
    )
}

/// What tells whether a database was rewritten while it was copied.
struct Moment {
    wal: Option<Vec<u8>>,
    size: u64,
    changed: Option<SystemTime>,
}

impl Moment {
    fn of(path: &Path, wal: &Path) -> Result<Moment> {
        let file =
            fs::metadata(path).with_context(|| format!("couldn't open {}", path.display()))?;
        if file.len() > MAX_BYTES {
            bail!("{} is too big for Grace to read", path.display());
        }
        Ok(Moment {
            wal: start_of(wal, WAL_HEADER)?.filter(|start| start.len() == WAL_HEADER),
            size: file.len(),
            changed: file.modified().ok(),
        })
    }

    fn still_holds(&self, after: &Moment) -> bool {
        self.wal == after.wal
            && (self.wal.is_some() || (self.size, self.changed) == (after.size, after.changed))
    }
}

/// A file's first bytes, or fewer if it's shorter; `None` when it isn't there.
fn start_of(path: &Path, len: usize) -> Result<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("couldn't open {}", path.display())),
    };
    let mut start = Vec::with_capacity(len);
    file.take(len as u64).read_to_end(&mut start)?;
    Ok(Some(start))
}

fn copy_file(from: &Path, to: &Path) -> Result<()> {
    let failed = || format!("couldn't copy {} to read it", from.display());
    let mut source = match File::open(from) {
        // The `-wal` can go at any moment, and then the check above says so.
        Err(err)
            if err.kind() == ErrorKind::NotFound && from.extension() != Some("db".as_ref()) =>
        {
            return Ok(());
        }
        source => source.with_context(failed)?.take(MAX_BYTES),
    };
    let mut copy = File::create(to).with_context(failed)?;
    io::copy(&mut source, &mut copy).with_context(failed)?;
    Ok(())
}

/// A folder that only the person can open, deleted with what's in it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Result<Folder> {
        static ONCE: Once = Once::new();
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let temp = std::env::temp_dir();
        ONCE.call_once(|| clear_left_behind(&temp));
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!(
            "{FOLDER}{}-{}-{next}",
            std::process::id(),
            timefmt::now_ms()
        );
        let folder = temp.join(name);
        // Fails when it's there already, so nobody can have put it there.
        create_private(&folder).with_context(|| format!("couldn't create {}", folder.display()))?;
        Ok(Folder(folder))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// On Windows and macOS the temporary folder is the person's own already. On
/// Linux everyone shares it.
#[cfg(unix)]
fn create_private(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(folder)
}

#[cfg(not(unix))]
fn create_private(folder: &Path) -> io::Result<()> {
    fs::create_dir(folder)
}

/// Deletes copies that a Grace which was stopped in the middle left.
fn clear_left_behind(temp: &Path) {
    for entry in fs::read_dir(temp).into_iter().flatten().flatten() {
        let ours = entry.file_name().to_string_lossy().starts_with(FOLDER);
        let old = || {
            let changed = entry.metadata().and_then(|folder| folder.modified()).ok()?;
            let age = SystemTime::now().duration_since(changed).ok()?;
            Some(age > LEFT_BEHIND)
        };
        if ours && entry.file_type().is_ok_and(|kind| kind.is_dir()) && old() == Some(true) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_no_copy_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE steps (idx); PRAGMA user_version = 1;")
            .unwrap();
        drop(db);
        let snapshot = Snapshot::of(&path).unwrap();
        assert!(snapshot.has_table("steps").unwrap());
        assert!(!snapshot.has_table("other").unwrap());
        let folder = snapshot._folder.0.clone();
        assert!(folder.join("chat.db").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&folder).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        drop(snapshot);
        assert!(!folder.exists());
        assert_eq!(version_of(&path), Some(1));
    }

    #[test]
    fn notices_a_database_rewritten_while_it_was_copied() {
        let dir = tempfile::tempdir().unwrap();
        let (path, wal) = (dir.path().join("chat.db"), dir.path().join("chat.db-wal"));
        fs::write(&path, "one").unwrap();
        let moment = || Moment::of(&path, &wal).unwrap();
        let before = moment();
        assert!(before.still_holds(&moment()));
        fs::write(&path, "three").unwrap();
        assert!(!before.still_holds(&moment()));

        fs::write(&wal, [1; 64]).unwrap();
        let before = moment();
        // More in the same `-wal`, and older pages moving to the database.
        fs::write(&wal, [1; 128]).unwrap();
        fs::write(&path, "longer").unwrap();
        assert!(before.still_holds(&moment()));
        fs::write(&wal, [2; 128]).unwrap();
        assert!(!before.still_holds(&moment()));
    }

    #[test]
    fn a_change_under_way_isnt_copied() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat.db");
        fs::write(&path, "x").unwrap();
        fs::write(dir.path().join("chat.db-journal"), "x").unwrap();
        let err = Snapshot::of(&path).err().unwrap().to_string();
        assert!(err.contains("tries again"), "{err}");
    }

    #[test]
    fn what_isnt_a_database_has_no_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat.db");
        for bytes in [&b""[..], b"SQLite format 3\0", &[7; 200]] {
            fs::write(&path, bytes).unwrap();
            assert_eq!(version_of(&path), None);
        }
        assert_eq!(version_of(&dir.path().join("none.db")), None);
    }
}
