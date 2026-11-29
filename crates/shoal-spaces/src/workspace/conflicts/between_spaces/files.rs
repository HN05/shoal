//! The files each branch head changed since its fork point, kept until the
//! head moves, which tell two branches that cannot conflict apart from
//! those a trial merge checks.
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use shoal_refs::CommitId;

use super::sides::Pair;
use crate::git;

/// Where a head's branch forked from the default branch, and the files it
/// changed since.
struct Changes {
    fork: CommitId,
    files: Vec<String>,
}

/// The files the default branch changed between two fork points, by the
/// pair of fork points in order.
type Between = HashMap<(CommitId, CommitId), Arc<Vec<String>>>;

/// The changes of each checked head, and the files the default branch
/// changed between two fork points.
#[derive(Default)]
pub struct ChangedFiles {
    heads: Mutex<HashMap<CommitId, Arc<Changes>>>,
    between: Mutex<Between>,
}

impl ChangedFiles {
    /// Whether the pair's branches, in the repository at `path`, may
    /// conflict: they changed a file in common, or a file one changed is a
    /// directory the other changed files in. Measured from the older fork
    /// point, a branch that forked later also carries what the default
    /// branch changed in between.
    pub(super) async fn may_conflict(&self, path: &Path, pair: &Pair<'_>) -> Result<bool> {
        let ours = self.of(path, &pair.side.head, pair.default).await?;
        let theirs = self.of(path, &pair.other.head, pair.default).await?;
        if overlap(&ours.files, &theirs.files) {
            return Ok(true);
        }
        if ours.fork == theirs.fork {
            return Ok(false);
        }
        let between = self.between(path, &ours.fork, &theirs.fork).await?;
        Ok(overlap(&ours.files, &between) || overlap(&between, &theirs.files))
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
        let files = git::conflicts::changed_between(path, fork.as_str(), head.as_str()).await?;
        let changes = Arc::new(Changes { fork, files });
        self.lock_heads().insert(head.clone(), changes.clone());
        Ok(changes)
    }

    /// The files that differ between the fork points `one` and `other`.
    async fn between(
        &self,
        path: &Path,
        one: &CommitId,
        other: &CommitId,
    ) -> Result<Arc<Vec<String>>> {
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

/// Whether a path of `one` is a path of `other`, or a directory above one
/// of them, or the reverse: a file and a directory of the same name
/// conflict too.
fn overlap(one: &[String], other: &[String]) -> bool {
    let paths: HashSet<&str> = one.iter().map(String::as_str).collect();
    let above: HashSet<&str> = one.iter().flat_map(|path| directories(path)).collect();
    other.iter().any(|path| {
        paths.contains(path.as_str())
            || above.contains(path.as_str())
            || directories(path).any(|directory| paths.contains(directory))
    })
}

/// The directories above `path`, such as `a` and `a/b` for `a/b/c`.
fn directories(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(end, _)| &path[..end])
}

#[cfg(test)]
mod tests;
