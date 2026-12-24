use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};

use super::Syncs;

/// SQLite's write-ahead log, which holds the commits since the last
/// checkpoint. Closing a file drops the locks its process holds on it, and
/// SQLite holds none on this one.
pub(super) struct LogFile {
    path: PathBuf,
    syncs: Syncs,
    #[cfg(any(test, feature = "test-support"))]
    failing: std::sync::atomic::AtomicBool,
}

impl LogFile {
    pub fn beside(database: &Path, syncs: Syncs) -> Self {
        let mut path = database.as_os_str().to_owned();
        path.push("-wal");
        Self {
            path: path.into(),
            syncs,
            #[cfg(any(test, feature = "test-support"))]
            failing: Default::default(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fail(&self) {
        (self.failing).store(true, std::sync::atomic::Ordering::Relaxed);
    }

    fn sync(&self) -> Result<()> {
        #[cfg(any(test, feature = "test-support"))]
        anyhow::ensure!(
            !self.failing.load(std::sync::atomic::Ordering::Relaxed),
            "the test fails syncs"
        );
        match self.syncs {
            Syncs::Kept => sync_file(&self.path),
            Syncs::Skipped => Ok(()),
        }
    }
}

/// A checkpoint syncs what it moves into the database before the log goes.
fn sync_file(path: &Path) -> Result<()> {
    let synced = match File::open(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        opened => opened.and_then(|file| file.sync_data()),
    };
    synced.with_context(|| format!("sync {}", path.display()))
}

pub(super) async fn sync(log: Arc<LogFile>) -> Result<()> {
    tokio::task::spawn_blocking(move || log.sync())
        .await
        .context("sync the state database")?
}

#[cfg(test)]
mod tests;
