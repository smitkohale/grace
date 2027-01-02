//! What Grace remembers of a folder's files since her last look: size, times
//! and hash. Before a command she reads only those that differ, as git does
//! with its index. The list is beside the checkpoints, in `.git/grace`. When
//! it's missing or damaged, every file is read.

use crate::fingerprint::fnv1a64;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// A file that changed this shortly before Grace looked can change again
/// without getting another time. Some disks only count every 2 seconds.
const MARGIN_NS: i64 = 2_000_000_000;
/// Changes whenever the list is written in another way.
const VERSION: &str = "1";

/// How a file looks from outside. Two that are alike hold the same, unless
/// someone set the time by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Stamp {
    size: u64,
    written_ns: i64,
    /// On Linux and a Mac, when anything about the file changed, which nobody
    /// can set. On Windows, when it was made.
    other_ns: i64,
    /// The file's number on the disk, where there is one.
    number: u64,
}

impl Stamp {
    /// `None` when the disk doesn't say when the file was written.
    pub(super) fn of(found: &Metadata) -> Option<Stamp> {
        #[cfg(unix)]
        let (other_ns, number) = {
            use std::os::unix::fs::MetadataExt;
            let seconds = found.ctime().checked_mul(1_000_000_000)?;
            (seconds.checked_add(found.ctime_nsec())?, found.ino())
        };
        #[cfg(not(unix))]
        let (other_ns, number) = (found.created().ok().and_then(ns).unwrap_or(0), 0);
        Some(Stamp {
            size: found.len(),
            written_ns: ns(found.modified().ok()?)?,
            other_ns,
            number,
        })
    }

    /// Whether any change after `looked_ns` gives the file another stamp.
    fn is_settled(&self, looked_ns: i64) -> bool {
        let newest = match cfg!(unix) {
            true => self.written_ns.max(self.other_ns),
            false => self.written_ns,
        };
        newest < looked_ns - MARGIN_NS
    }
}

/// Nanoseconds since 1970.
pub(super) fn ns(time: SystemTime) -> Option<i64> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_nanos()).ok()
}

#[derive(Debug, Default)]
pub(super) struct Known {
    /// When Grace began to look, by the disk's own clock.
    pub(super) looked_ns: i64,
    /// The commit that holds all these files, so that git keeps them.
    pub(super) commit: String,
    /// That commit's tree.
    pub(super) tree: String,
    /// Stands for all that went into the tree. Empty when something had to be
    /// left out of it.
    pub(super) holds: String,
    files: HashMap<String, (Stamp, String)>,
}

impl Known {
    /// `files` are paths with their stamps from before they were read, and
    /// the hashes of what was read.
    pub(super) fn new<'a>(
        looked_ns: i64,
        commit: &str,
        files: impl Iterator<Item = (&'a str, Stamp, &'a str)>,
    ) -> Known {
        let files = files.filter(|(_, stamp, _)| stamp.is_settled(looked_ns));
        Known {
            looked_ns,
            commit: commit.to_string(),
            tree: String::new(),
            holds: String::new(),
            files: files
                .map(|(path, stamp, hash)| (path.to_string(), (stamp, hash.to_string())))
                .collect(),
        }
    }

    /// The hash of the file, when it still looks the same.
    pub(super) fn hash(&self, path: &str, stamp: &Stamp) -> Option<&str> {
        let (then, hash) = self.files.get(path)?;
        (then == stamp).then_some(hash)
    }

    pub(super) fn to_bytes(&self) -> Vec<u8> {
        let (commit, tree, holds) = (&self.commit, &self.tree, &self.holds);
        let mut text = format!("{VERSION} {} {commit} {tree} {holds}\0", self.looked_ns);
        for (path, (stamp, hash)) in &self.files {
            let Stamp {
                size,
                written_ns,
                other_ns,
                number,
            } = stamp;
            text += &format!("{size} {written_ns} {other_ns} {number} {hash} {path}\0");
        }
        let sum = fnv1a64(text.as_bytes());
        (text + &sum).into_bytes()
    }

    /// `None` for anything that isn't just as [`Known::to_bytes`] wrote it.
    pub(super) fn from_bytes(bytes: &[u8]) -> Option<Known> {
        let text = std::str::from_utf8(bytes).ok()?;
        let (text, sum) = text.split_at_checked(text.rfind('\0')? + 1)?;
        if fnv1a64(text.as_bytes()) != sum {
            return None;
        }
        let mut lines = text.split_terminator('\0');
        let mut first = lines.next()?.splitn(5, ' ');
        if first.next()? != VERSION {
            return None;
        }
        let mut known = Known {
            looked_ns: first.next()?.parse().ok()?,
            commit: first.next()?.to_string(),
            tree: first.next()?.to_string(),
            holds: first.next()?.to_string(),
            files: HashMap::new(),
        };
        for line in lines {
            let mut parts = line.splitn(6, ' ');
            let stamp = Stamp {
                size: parts.next()?.parse().ok()?,
                written_ns: parts.next()?.parse().ok()?,
                other_ns: parts.next()?.parse().ok()?,
                number: parts.next()?.parse().ok()?,
            };
            let hash = parts.next()?.to_string();
            known.files.insert(parts.next()?.to_string(), (stamp, hash));
        }
        Some(known)
    }
}

/// What the system says about files, one folder at a time. On Windows, asking
/// for each file opens it, and the virus scanner looks on.
#[derive(Default)]
pub(super) struct Listing(HashMap<PathBuf, HashMap<OsString, Metadata>>);

impl Listing {
    pub(super) fn find(&mut self, file: &Path) -> std::io::Result<Metadata> {
        if let (Some(folder), Some(name)) = (file.parent(), file.file_name()) {
            if !self.0.contains_key(folder) {
                let entries = fs::read_dir(folder).into_iter().flatten().flatten();
                let entries =
                    entries.filter_map(|one| Some((one.file_name(), one.metadata().ok()?)));
                self.0.insert(folder.to_path_buf(), entries.collect());
            }
            if let Some(found) = self.0[folder].get(name) {
                return Ok(found.clone());
            }
        }
        // Not there, or under other capitals.
        fs::symlink_metadata(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOKED: i64 = 1_800_000_000_000_000_000;

    fn stamp(written_ns: i64) -> Stamp {
        Stamp {
            size: 4,
            written_ns,
            other_ns: 5,
            number: 6,
        }
    }

    fn known(path: &str, written_ns: i64) -> Known {
        let files = [(path, stamp(written_ns), "abc")];
        Known::new(LOOKED, "def", files.into_iter())
    }

    #[test]
    fn a_list_comes_back_as_it_was() {
        let old = LOOKED - 3 * MARGIN_NS;
        let odd = "a folder/with\na line.txt";
        let back = Known::from_bytes(&known(odd, old).to_bytes()).unwrap();
        assert_eq!((back.looked_ns, back.commit.as_str()), (LOOKED, "def"));
        assert_eq!(back.hash(odd, &stamp(old)), Some("abc"));
        assert_eq!(back.hash(odd, &stamp(old + 1)), None);
        assert_eq!(back.hash("other.txt", &stamp(old)), None);
    }

    #[test]
    fn a_file_that_just_changed_or_is_from_the_future_is_not_remembered() {
        for written in [LOOKED - 1, LOOKED, LOOKED + 1, LOOKED + 9 * MARGIN_NS] {
            let known = known("menu.txt", written);
            assert_eq!(known.hash("menu.txt", &stamp(written)), None, "{written}");
        }
    }

    #[test]
    fn a_damaged_list_is_no_list() {
        let whole = known("menu.txt", LOOKED - 3 * MARGIN_NS).to_bytes();
        for end in 0..whole.len() {
            assert!(Known::from_bytes(&whole[..end]).is_none(), "{end}");
        }
        for at in 0..whole.len() {
            let mut other = whole.clone();
            other[at] ^= 1;
            assert!(Known::from_bytes(&other).is_none(), "{at}");
        }
    }

    #[test]
    fn a_listing_says_what_asking_for_each_file_says() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("menu.txt"), "tea\n").unwrap();
        fs::create_dir(temp.path().join("src")).unwrap();
        let mut listing = Listing::default();
        for name in ["menu.txt", "src"] {
            let file = temp.path().join(name);
            let (one, other) = (listing.find(&file).unwrap(), fs::symlink_metadata(&file));
            assert_eq!(Stamp::of(&one), Stamp::of(&other.unwrap()));
            assert_eq!(one.is_dir(), name == "src");
        }
        let gone = listing.find(&temp.path().join("gone/menu.txt"));
        assert_eq!(gone.unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }
}
