//! The clones of the Git sources in the state directory, one per source,
//! which a pass reads in place. Fetching runs beside agent launches; only
//! putting what it fetched in place takes the pass lock, so a launch never
//! waits on the network.
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use shoal_core::git::source_clone;
use shoal_refs::{BranchName, CommitId};

#[derive(Clone)]
pub(crate) struct Clones {
    directory: PathBuf,
}

/// What a fetch brought, to put in place under the pass lock.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Fetched {
    Unchanged,
    /// The branch moved to this commit.
    Moved(CommitId),
    /// A new clone, made beside the place it takes, for a source without
    /// one or whose clone was made for another URL or branch.
    Cloned(PathBuf),
}

impl Clones {
    pub(crate) fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    /// Where the clone of the source `name` lives.
    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    /// Fetch the clone of the source `name`, or make a new one where it has
    /// none for `branch` of `url`.
    pub(crate) async fn fetch(
        &self,
        name: &str,
        url: &str,
        branch: Option<&BranchName>,
    ) -> Result<Fetched> {
        let path = self.path(name);
        if path.is_dir() && source_clone::is_clone_of(&path, url, branch).await? {
            return Ok(match source_clone::fetch(&path).await? {
                Some(commit) => Fetched::Moved(commit),
                None => Fetched::Unchanged,
            });
        }
        let staged = self.directory.join(format!(".{name}.new"));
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

    /// Put what a fetch of the source `name` brought in place; whether its
    /// files changed.
    pub(crate) async fn apply(&self, name: &str, fetched: Fetched) -> Result<bool> {
        let path = self.path(name);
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

    /// Which clones to remove: each whose source `sources` does not name,
    /// such as one removed from the config or turned off. It removes
    /// nothing itself.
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
            if !name.to_str().is_some_and(|name| sources.contains(name)) {
                removals.clones.push(entry.path());
            }
        }
        Ok(removals)
    }

    /// Remove the clones `removals` names.
    pub(crate) fn remove(&self, removals: Removals) -> Result<()> {
        for clone in &removals.clones {
            remove(clone)?;
        }
        Ok(())
    }
}

/// The clones [`Clones::removals`] found to remove, which only
/// [`Clones::remove`] acts on.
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
