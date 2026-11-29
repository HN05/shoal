//! The files each branch head changed since its fork point, kept until the
//! head moves, which tell two branches that cannot conflict apart from
//! those a trial merge checks.
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use shoal_refs::CommitId;

use super::sides::Pair;
use crate::git::{self, conflicts::ChangedPaths};

/// Where a head's branch forked from the default branch, and the paths it
/// changed since.
struct Changes {
    fork: CommitId,
    paths: ChangedPaths,
}

/// The paths the default branch changed between two fork points, by the
/// pair of fork points in order.
type Between = HashMap<(CommitId, CommitId), Arc<ChangedPaths>>;

/// The changes of each checked head, and the files the default branch
/// changed between two fork points.
#[derive(Default)]
pub struct ChangedFiles {
    heads: Mutex<HashMap<CommitId, Arc<Changes>>>,
    between: Mutex<Between>,
}

impl ChangedFiles {
    /// Whether the pair's branches, in the repository whose Git directory
    /// is `path`, may conflict, as [`overlap`] decides. Measured from the
    /// older fork point, a branch that forked later also carries what the
    /// default branch changed in between.
    pub(super) async fn may_conflict(&self, path: &Path, pair: &Pair<'_>) -> Result<bool> {
        let ours = self.of(path, &pair.side.head, pair.default).await?;
        let theirs = self.of(path, &pair.other.head, pair.default).await?;
        if overlap(&ours.paths, &theirs.paths) {
            return Ok(true);
        }
        if ours.fork == theirs.fork {
            return Ok(false);
        }
        let between = self.between(path, &ours.fork, &theirs.fork).await?;
        Ok(overlap(&ours.paths, &between) || overlap(&between, &theirs.paths))
    }

    /// Forget the heads not in `heads`, which moved on or went, and what
    /// the default branch changed between forks none of them has.
    pub(super) fn keep_only(&self, heads: &HashSet<CommitId>) {
        let mut kept = self.lock_heads();
        kept.retain(|head, _| heads.contains(head));
        let forks: HashSet<&CommitId> = kept.values().map(|changes| &changes.fork).collect();
        (self.lock_between())
            .retain(|(one, other), _| forks.contains(one) && forks.contains(other));
    }

    /// What `head` changed since its fork point from `default`. A head's
    /// branch forked where it forked, so this holds while the head does.
    async fn of(&self, path: &Path, head: &CommitId, default: &CommitId) -> Result<Arc<Changes>> {
        if let Some(changes) = self.lock_heads().get(head) {
            return Ok(changes.clone());
        }
        let fork = git::diff::merge_base_of(path, head.as_str(), default.as_str()).await?;
        let paths = git::conflicts::changed_between(path, fork.as_str(), head.as_str()).await?;
        let changes = Arc::new(Changes { fork, paths });
        self.lock_heads().insert(head.clone(), changes.clone());
        Ok(changes)
    }

    /// The paths that differ between the fork points `one` and `other`.
    async fn between(
        &self,
        path: &Path,
        one: &CommitId,
        other: &CommitId,
    ) -> Result<Arc<ChangedPaths>> {
        let key = match one.as_str() <= other.as_str() {
            true => (one.clone(), other.clone()),
            false => (other.clone(), one.clone()),
        };
        if let Some(files) = self.lock_between().get(&key) {
            return Ok(files.clone());
        }
        let files = git::conflicts::changed_between(path, key.0.as_str(), key.1.as_str()).await?;
        let files = Arc::new(files);
        self.lock_between().insert(key, files.clone());
        Ok(files)
    }

    fn lock_heads(&self) -> std::sync::MutexGuard<'_, HashMap<CommitId, Arc<Changes>>> {
        self.heads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_between(&self) -> std::sync::MutexGuard<'_, Between> {
        self.between.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whether a change of `one` may collide with a change of `other`: they
/// changed the same path, a file one changed is a directory the other
/// changed something in, or one changed something in a directory the other
/// deleted a file from, which a directory rename on its side moves.
fn overlap(one: &ChangedPaths, other: &ChangedPaths) -> bool {
    let (one, other) = (Index::of(one), Index::of(other));
    one.paths.iter().any(|path| other.collides(path))
        || other.paths.iter().any(|path| one.emptied_holds(path))
}

/// The paths of one side's changes, with the directories above them and
/// those it deleted a file from.
struct Index<'a> {
    paths: HashSet<&'a str>,
    above: HashSet<&'a str>,
    emptied: HashSet<&'a str>,
}

impl<'a> Index<'a> {
    fn of(changed: &'a ChangedPaths) -> Self {
        let paths = changed.paths.iter().map(String::as_str);
        let above = paths.clone().flat_map(directories);
        // A file deleted at the top level empties no directory a rename moves.
        let emptied = (changed.deleted.iter()).filter_map(|path| directories(path).last());
        Self {
            paths: paths.collect(),
            above: above.collect(),
            emptied: emptied.collect(),
        }
    }

    /// Whether `path`, a change of the other side, collides with these.
    fn collides(&self, path: &str) -> bool {
        self.paths.contains(path)
            || self.above.contains(path)
            || directories(path).any(|directory| self.paths.contains(directory))
            || self.emptied_holds(path)
    }

    /// Whether `path` lies in a directory these deleted a file from.
    fn emptied_holds(&self, path: &str) -> bool {
        directories(path).any(|directory| self.emptied.contains(directory))
    }
}

/// The directories above `path`, such as `a` and `a/b` for `a/b/c`.
fn directories(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(end, _)| &path[..end])
}

#[cfg(test)]
mod tests;
