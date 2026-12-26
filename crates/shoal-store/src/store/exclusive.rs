//! The daemon's ownership lock keeps other processes off a database, and
//! SQLite's locks let every connection of one process in. A second store
//! that opened a database beside a live one would append to the log behind
//! the first store's live state, so a store refuses a database another store
//! holds, in this process or another.
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// A lock on a file beside the database, which each open describes anew,
/// so it refuses a second store of the same process too. SQLite's own locks
/// on the database stay apart from it. Held until the store's thread has
/// closed its connections.
pub(super) struct Exclusive {
    lock: File,
}

impl Exclusive {
    pub fn take(database: &Path) -> Result<Self> {
        let path = lock_path(database);
        let file = (OpenOptions::new().create(true).truncate(false).write(true))
            .open(&path)
            .with_context(|| format!("open {}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { lock: file }),
            Err(TryLockError::WouldBlock) => bail!(
                "another store holds {}: shut it down before opening the database again",
                database.display()
            ),
            Err(TryLockError::Error(error)) => {
                Err(error).with_context(|| format!("lock {}", path.display()))
            }
        }
    }
}

/// Closing the file would leave it locked while a child that another thread
/// forked meanwhile holds a copy of the file, until that child runs its
/// program.
impl Drop for Exclusive {
    fn drop(&mut self) {
        let _ = self.lock.unlock();
    }
}

fn lock_path(database: &Path) -> PathBuf {
    let mut path = database.as_os_str().to_owned();
    path.push(".lock");
    path.into()
}

#[cfg(test)]
mod tests;
