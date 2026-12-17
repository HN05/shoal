//! A repository's `actions/cache` entries, a directory each: its record
//! and its archive.
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use shoal_core::fsutil::atomic::{Permissions, ReplaceOptions, replace_atomically};

use super::selection::{Entry, EntryId};
use crate::time::UnixTime;

const RECORD: &str = "entry.json";
const UPLOAD: &str = "upload";
const ARCHIVE: &str = "archive";

/// The entries in one repository's directory.
/// The entries a directory holds.
#[derive(Debug, Default)]
pub struct Listing {
    pub entries: Vec<(EntryId, Entry)>,
    /// Entries whose record cannot be read, which no job restores.
    pub unreadable: Vec<EntryId>,
}

#[derive(Debug, Clone)]
pub struct Entries {
    dir: PathBuf,
}

impl Entries {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Every entry with a record. A directory without one, as a crash
    /// during a reservation leaves, holds nothing a job restores.
    pub fn list(&self) -> Result<Listing> {
        let listing = match fs::read_dir(&self.dir) {
            Ok(listing) => listing,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Listing::default()),
            Err(error) => {
                return Err(error).with_context(|| format!("read {}", self.dir.display()));
            }
        };
        let mut found = Listing::default();
        for item in listing {
            let name = item?.file_name();
            let Some(id) = name.to_str().and_then(EntryId::parse) else {
                continue;
            };
            match self.read(id) {
                Ok(Some(entry)) => found.entries.push((id, entry)),
                Ok(None) => {}
                Err(_) => found.unreadable.push(id),
            }
        }
        Ok(found)
    }

    pub fn read(&self, id: EntryId) -> Result<Option<Entry>> {
        let path = self.entry_dir(id).join(RECORD);
        match fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text)
                .map(Some)
                .with_context(|| format!("read {}", path.display())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
        }
    }

    /// Record `entry` under a new ID, which its upload then names.
    pub fn reserve(&self, entry: &Entry) -> Result<EntryId> {
        fs::create_dir_all(&self.dir).with_context(|| format!("create {}", self.dir.display()))?;
        loop {
            let id = EntryId::from_bits(uuid::Uuid::new_v4().as_u64_pair().0);
            match fs::create_dir(self.entry_dir(id)) {
                Ok(()) => {
                    self.write(id, entry)?;
                    return Ok(id);
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("reserve in {}", self.dir.display()));
                }
            }
        }
    }

    /// The file the upload of `id` writes its chunks into, each at its
    /// offset.
    pub fn upload(&self, id: EntryId) -> PathBuf {
        self.entry_dir(id).join(UPLOAD)
    }

    pub fn archive(&self, id: EntryId) -> PathBuf {
        self.entry_dir(id).join(ARCHIVE)
    }

    /// Make the upload of `id` its archive, which jobs then restore.
    pub fn commit(&self, id: EntryId, mut entry: Entry) -> Result<()> {
        let (upload, archive) = (self.upload(id), self.archive(id));
        match fs::rename(&upload, &archive) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => ensure_archive(&archive)?,
            Err(error) => {
                return Err(error).with_context(|| format!("commit {}", upload.display()));
            }
        }
        entry.complete = true;
        self.write(id, &entry)
    }

    /// Record that a job restored `entry` at `now`.
    pub fn used(&self, id: EntryId, mut entry: Entry, now: UnixTime) -> Result<()> {
        entry.used_at = now;
        self.write(id, &entry)
    }

    pub fn delete(&self, id: EntryId) -> Result<()> {
        let dir = self.entry_dir(id);
        match fs::remove_dir_all(&dir) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(error).with_context(|| format!("delete {}", dir.display()))
            }
            _ => Ok(()),
        }
    }

    fn write(&self, id: EntryId, entry: &Entry) -> Result<()> {
        let path = self.entry_dir(id).join(RECORD);
        let options = ReplaceOptions {
            permissions: Permissions::Temporary,
            sync: false,
        };
        replace_atomically(&path, &serde_json::to_vec(entry)?, options)
            .with_context(|| format!("write {}", path.display()))
    }

    pub(super) fn entry_dir(&self, id: EntryId) -> PathBuf {
        self.dir.join(id.get().to_string())
    }
}

/// Create an empty `archive` unless one exists: an archive of no bytes
/// gets no chunk, and a commit retried after its rename already moved the
/// upload there.
fn ensure_archive(archive: &Path) -> Result<()> {
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(archive)
    {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error).with_context(|| format!("create {}", archive.display())),
    }
}

#[cfg(test)]
mod tests;
