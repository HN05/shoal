use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use shoal_refs::CommitId;

use super::sides::Pair;
use crate::git::{self, conflicts::ChangedPaths};

#[derive(Default)]
pub struct ChangedFiles(Mutex<HashMap<(CommitId, CommitId), Arc<ChangedPaths>>>);

impl ChangedFiles {
    /// Two branches forked from the same commit share that base with every
    /// other such branch, so each head's paths are listed once. Branches with
    /// several merge bases may conflict: no one base shows what a merge
    /// combining them compares.
    pub(super) async fn may_conflict(&self, path: &Path, pair: &Pair<'_>) -> Result<bool> {
        let (head, other) = (&pair.side.head, &pair.other.head);
        let [base] = &git::diff::merge_bases(path, head.as_str(), other.as_str()).await?[..] else {
            return Ok(true);
        };
        let ours = self.since(path, base, head).await?;
        let theirs = self.since(path, base, other).await?;
        Ok(overlap(&ours, &theirs))
    }

    pub(super) fn keep_only(&self, heads: &HashSet<CommitId>) {
        self.lock().retain(|(_, head), _| heads.contains(head));
    }

    async fn since(
        &self,
        path: &Path,
        base: &CommitId,
        head: &CommitId,
    ) -> Result<Arc<ChangedPaths>> {
        let key = (base.clone(), head.clone());
        if let Some(paths) = self.lock().get(&key) {
            return Ok(paths.clone());
        }
        let paths = git::conflicts::changed_between(path, base.as_str(), head.as_str()).await?;
        let paths = Arc::new(paths);
        self.lock().insert(key, paths.clone());
        Ok(paths)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(CommitId, CommitId), Arc<ChangedPaths>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A rename of a directory, or of one above it, moves what one side changed in
/// a directory that holds a file the other deleted.
fn overlap(one: &ChangedPaths, other: &ChangedPaths) -> bool {
    let (one, other) = (Index::of(one), Index::of(other));
    one.paths.iter().any(|path| other.collides(path))
        || other.paths.iter().any(|path| one.emptied_holds(path))
}

struct Index<'a> {
    paths: HashSet<&'a str>,
    above: HashSet<&'a str>,
    emptied: HashSet<&'a str>,
}

impl<'a> Index<'a> {
    fn of(changed: &'a ChangedPaths) -> Self {
        let paths = changed.paths.iter().map(String::as_str);
        let above = paths.clone().flat_map(directories);
        // A file deleted at the top level lies in no directory a rename moves.
        let emptied = (changed.deleted.iter()).flat_map(|path| directories(path));
        Self {
            paths: paths.collect(),
            above: above.collect(),
            emptied: emptied.collect(),
        }
    }

    fn collides(&self, path: &str) -> bool {
        self.paths.contains(path)
            || self.above.contains(path)
            || directories(path).any(|directory| self.paths.contains(directory))
            || self.emptied_holds(path)
    }

    fn emptied_holds(&self, path: &str) -> bool {
        directories(path).any(|directory| self.emptied.contains(directory))
    }
}

fn directories(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(end, _)| &path[..end])
}

#[cfg(test)]
mod tests;
