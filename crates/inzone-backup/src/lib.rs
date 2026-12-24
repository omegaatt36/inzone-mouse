//! Backups on disk: one JSON file for each state the mouse was in before a
//! write.
//!
//! Files are only ever added. None is overwritten or deleted, so a bug or a
//! misread mouse cannot cost an earlier backup.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use inzone_core::backup::{Backup, BackupError};
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use thiserror::Error;

/// Names are in UTC, so that they sort by age whatever the clock's time zone
/// does in between.
const NAME: &str = "%Y%m%dT%H%M%S%.3fZ";

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{}: {source}", path.display())]
    Content {
        path: PathBuf,
        #[source]
        source: BackupError,
    },
}

impl StoreError {
    fn io(path: &Path) -> impl FnOnce(io::Error) -> Self + '_ {
        |source| Self::Io {
            path: path.to_owned(),
            source,
        }
    }
}

/// A backup and the file it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub path: PathBuf,
    pub backup: Backup,
}

impl Kept {
    /// When it was made, in the user's time zone; the file's name if that
    /// does not tell.
    pub fn label(&self) -> String {
        self.label_in(TimeZone::system())
    }

    fn label_in(&self, zone: TimeZone) -> String {
        match made_at(&self.path) {
            Some(at) => zone
                .to_datetime(at)
                .strftime("%Y-%m-%d %H:%M:%S")
                .to_string(),
            None => self
                .path
                .file_name()
                .unwrap_or(self.path.as_os_str())
                .to_string_lossy()
                .into_owned(),
        }
    }
}

/// What is in the folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    /// Newest first.
    pub kept: Vec<Kept>,
    /// Backup files that could not be read, and why.
    pub unreadable: Vec<(PathBuf, String)>,
}

/// The folder that holds the backups.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The usual folder: `~/.local/share/inzone-mouse` on Linux and
    /// `~/Library/Application Support/inzone-mouse` on macOS. The fake mouse
    /// has one of its own, so that its made-up profiles are never offered to a
    /// real one. `None` if the system names no such place.
    pub fn usual(fake: bool) -> Option<Self> {
        let folder = if fake { "fake-backups" } else { "backups" };
        Some(Self::new(
            dirs::data_dir()?.join("inzone-mouse").join(folder),
        ))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Puts `backup` in a new file, unless the newest one holds the same.
    /// Returns where it is.
    pub fn keep(&self, backup: &Backup) -> Result<Kept, StoreError> {
        self.keep_at(backup, Timestamp::now())
    }

    fn keep_at(&self, backup: &Backup, now: Timestamp) -> Result<Kept, StoreError> {
        if let Some(path) = self.files()?.into_iter().next() {
            if let Ok(newest) = load(&path) {
                if newest.backup == *backup {
                    return Ok(newest);
                }
            }
        }
        fs::create_dir_all(&self.dir).map_err(StoreError::io(&self.dir))?;
        let path = write_new(&self.dir, backup.to_json().as_bytes(), now)?;
        Ok(Kept {
            path,
            backup: backup.clone(),
        })
    }

    /// Reads all backups. A missing folder has none.
    pub fn list(&self) -> Result<Listing, StoreError> {
        let mut listing = Listing::default();
        for path in self.files()? {
            match load(&path) {
                Ok(kept) => listing.kept.push(kept),
                Err(StoreError::Io { source, .. }) => {
                    listing.unreadable.push((path, source.to_string()))
                }
                Err(StoreError::Content { source, .. }) => {
                    listing.unreadable.push((path, source.to_string()))
                }
            }
        }
        Ok(listing)
    }

    /// The backup files, newest first.
    fn files(&self) -> Result<Vec<PathBuf>, StoreError> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(StoreError::io(&self.dir)(err)),
        };
        let mut files = Vec::new();
        for entry in entries {
            let path = entry.map_err(StoreError::io(&self.dir))?.path();
            if made_at(&path).is_some() {
                files.push(path);
            }
        }
        files.sort_unstable_by(|a, b| b.cmp(a));
        Ok(files)
    }
}

/// Reads one backup file, wherever it is.
pub fn load(path: &Path) -> Result<Kept, StoreError> {
    let text = fs::read_to_string(path).map_err(StoreError::io(path))?;
    let backup = Backup::from_json(&text).map_err(|source| StoreError::Content {
        path: path.to_owned(),
        source,
    })?;
    Ok(Kept {
        path: path.to_owned(),
        backup,
    })
}

fn made_at(path: &Path) -> Option<Timestamp> {
    if path.extension()? != "json" {
        return None;
    }
    let at = DateTime::strptime(NAME, path.file_stem()?.to_str()?).ok()?;
    TimeZone::UTC.to_timestamp(at).ok()
}

/// Writes a file named after `now`, or the next free millisecond. It gets its
/// name only once it is complete and on the disk: the write it guards against
/// comes right after.
fn write_new(dir: &Path, content: &[u8], now: Timestamp) -> Result<PathBuf, StoreError> {
    let mut at = now;
    loop {
        let name = at.strftime(NAME).to_string();
        let path = dir.join(format!("{name}.json"));
        let part = dir.join(format!("{name}.part"));
        match File::create_new(&part) {
            Ok(_) if path.exists() => {
                fs::remove_file(&part).map_err(StoreError::io(&part))?;
            }
            Ok(mut file) => {
                let written = file
                    .write_all(content)
                    .and_then(|()| file.sync_all())
                    .and_then(|()| fs::rename(&part, &path));
                return match written {
                    Ok(()) => Ok(path),
                    Err(err) => {
                        let _ = fs::remove_file(&part);
                        Err(StoreError::io(&path)(err))
                    }
                };
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(StoreError::io(&part)(err)),
        }
        at += SignedDuration::from_millis(1);
    }
}

#[cfg(test)]
mod tests {
    use inzone_core::backup::SavedProfile;
    use inzone_core::settings::ProfileSlot;

    use super::*;

    fn backup(name: &str) -> Backup {
        Backup {
            active: ProfileSlot::new(1).unwrap(),
            profiles: std::array::from_fn(|_| SavedProfile {
                name: name.to_owned(),
                enabled: true,
                function: vec![1, 0, 0, 15, 0, 1, 100, 0xff, 0xff, 0xff],
                button_types: vec![0xff; 5],
                button_targets: vec![0xff; 15],
            }),
        }
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn names(listing: &Listing) -> Vec<&str> {
        listing
            .kept
            .iter()
            .map(|k| k.backup.profiles[0].name.as_str())
            .collect()
    }

    #[test]
    fn backups_are_listed_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        // The folder does not exist until something is kept.
        let store = Store::new(dir.path().join("a/b"));
        assert_eq!(store.list().unwrap(), Listing::default());

        let early = at("2026-12-24T03:45:01.5Z");
        let first = store.keep_at(&backup("one"), early).unwrap();
        assert!(first.path.ends_with("20261224T034501.500Z.json"));
        assert_eq!(load(&first.path).unwrap(), first);
        // The same moment again: neither file is lost.
        store.keep_at(&backup("two"), early).unwrap();
        store
            .keep_at(&backup("three"), at("2027-01-01T00:00:00Z"))
            .unwrap();
        assert_eq!(names(&store.list().unwrap()), ["three", "two", "one"]);
        assert_eq!(fs::read_dir(store.dir()).unwrap().count(), 3);
    }

    #[test]
    fn a_state_is_kept_once_until_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let first = store.keep(&backup("one")).unwrap();
        assert_eq!(store.keep(&backup("one")).unwrap(), first);
        store.keep(&backup("two")).unwrap();
        store.keep(&backup("one")).unwrap();
        assert_eq!(names(&store.list().unwrap()), ["one", "two", "one"]);
    }

    #[test]
    fn a_damaged_file_hides_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        store
            .keep_at(&backup("one"), at("2026-01-01T00:00:00Z"))
            .unwrap();
        let bad = dir.path().join("20260202T000000.000Z.json");
        fs::write(&bad, "{").unwrap();
        fs::write(dir.path().join("notes.json"), "{").unwrap();
        let listing = store.list().unwrap();
        assert_eq!(names(&listing), ["one"]);
        assert_eq!(listing.unreadable.len(), 1);
        assert_eq!(listing.unreadable[0].0, bad);
        // Nor does it stand in for a backup.
        store.keep(&backup("one")).unwrap();
        assert_eq!(names(&store.list().unwrap()), ["one", "one"]);
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, "").unwrap();
        let store = Store::new(file.join("sub"));
        assert!(store.keep(&backup("one")).is_err());
    }

    #[test]
    fn the_label_is_in_local_time() {
        let kept = |name: &str| Kept {
            path: name.into(),
            backup: backup(""),
        };
        let taipei = TimeZone::fixed(jiff::tz::offset(8));
        assert_eq!(
            kept("x/20261224T234501.500Z.json").label_in(taipei.clone()),
            "2026-12-25 07:45:01"
        );
        assert_eq!(kept("x/mine.json").label_in(taipei), "mine.json");
    }
}
