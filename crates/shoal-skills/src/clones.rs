//! waits on the network. Fetches of one source take turns, since a new
//! clone is staged in one place per source.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::{Context, Result};
use shoal_git::source_clone;
use shoal_refs::{BranchName, CommitId};

#[derive(Clone)]
pub(crate) struct Clones {
    directory: PathBuf,
    turns: Arc<Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>>,
}

/// A source's turn to fetch and put what it fetched in place: while one
/// lives, no other fetch of the source runs.
pub(crate) struct Turn {
    name: String,
    _held: tokio::sync::OwnedMutexGuard<()>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Fetched {
    Unchanged,
    Moved(CommitId),
    Cloned(PathBuf),
}

impl Clones {
    pub(crate) fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            turns: Arc::default(),
        }
    }

    /// Wait for the source `name`'s turn to fetch.
    pub(crate) async fn turn(&self, name: &str) -> Turn {
        let lock = (self.turns.lock().unwrap_or_else(PoisonError::into_inner))
            .entry(name.to_owned())
            .or_default()
            .clone();
        Turn {
            name: name.to_owned(),
            _held: lock.lock_owned().await,
        }
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    /// Fetch the clone of the source whose `turn` it is, or make a new one
    /// where it has none for `branch` of `url`.
    pub(crate) async fn fetch(
        &self,
        turn: &Turn,
        url: &str,
        branch: Option<&BranchName>,
    ) -> Result<Fetched> {
        let name = turn.name.as_str();
        let path = self.path(name);
        if path.is_dir() && source_clone::is_clone_of(&path, url, branch).await? {
            return Ok(match source_clone::fetch(&path).await? {
                Some(commit) => Fetched::Moved(commit),
                None => Fetched::Unchanged,
            });
        }
        let staged = self.staged(name);
        remove(&staged)?;
        fs::create_dir_all(&self.directory)
            .with_context(|| format!("create {}", self.directory.display()))?;
        let cloned = source_clone::clone(url, branch, &staged).await;
        if let Err(error) = cloned {
            remove(&staged)?;
            return Err(error);
        }
        Ok(Fetched::Cloned(staged))
    }

    /// Where a new clone of the source `name` is made before it takes the
    /// clone's place.
    fn staged(&self, name: &str) -> PathBuf {
        self.directory.join(format!(".{name}.new"))
    }

    /// Put what a fetch of the source whose `turn` it is brought in place;
    /// whether its files changed.
    pub(crate) async fn apply(&self, turn: &Turn, fetched: Fetched) -> Result<bool> {
        let path = self.path(&turn.name);
        match fetched {
            Fetched::Unchanged => Ok(false),
            Fetched::Moved(commit) => {
                source_clone::check_out(&path, &commit).await?;
                Ok(true)
            }
            Fetched::Cloned(staged) => {
                remove(&path)?;
                fs::rename(&staged, &path)
                    .with_context(|| format!("move {} to {}", staged.display(), path.display()))?;
                Ok(true)
            }
        }
    }

    /// such as one removed from the config or turned off, with what a
    /// fetch of it staged. A source's fetch removes what an earlier one
    /// left staged in its turn. It removes nothing itself.
    pub(crate) fn removals(&self, sources: &BTreeSet<String>) -> Result<Removals> {
        let entries = match fs::read_dir(&self.directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Removals::default());
            }
            entries => entries.with_context(|| format!("read {}", self.directory.display()))?,
        };
        let mut removals = Removals::default();
        for entry in entries {
            let entry = entry.with_context(|| format!("read {}", self.directory.display()))?;
            let name = entry.file_name();
            let source = name.to_str().map(|name| {
                (name
                    .strip_prefix('.')
                    .and_then(|name| name.strip_suffix(".new")))
                .unwrap_or(name)
            });
            if !source.is_some_and(|source| sources.contains(source)) {
                removals.clones.push(entry.path());
            }
        }
        Ok(removals)
    }

    pub(crate) fn remove(&self, removals: Removals) -> Result<()> {
        for clone in &removals.clones {
            remove(clone)?;
        }
        Ok(())
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
#[must_use]
pub(crate) struct Removals {
    clones: Vec<PathBuf>,
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result.with_context(|| format!("remove {}", path.display())),
    }
}

#[cfg(test)]
mod tests;
