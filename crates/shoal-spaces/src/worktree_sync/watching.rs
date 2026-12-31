//! Each synced copy is watched, so a save starts a round.
use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use shoal_ids::worktree_ids::WorktreeId;
use tokio::sync::Notify;

use super::SyncedCopy;

/// Paths noted beyond this many leave the copy to a round to find.
const MAX_NOTED: usize = 4096;

/// What changed in a watched copy since it was last taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Noted {
    /// Paths relative to the copy.
    Paths(BTreeSet<String>),
    /// The watcher lost events, or noted too many to name.
    Unknown,
}

impl Noted {
    fn add(&mut self, path: Option<String>) {
        let Self::Paths(paths) = self else {
            return;
        };
        match path {
            Some(path) if paths.len() < MAX_NOTED => {
                paths.insert(path);
            }
            _ => *self = Self::Unknown,
        }
    }
}

/// The changes the watchers noted, gathered per worktree until taken.
#[derive(Default)]
pub(super) struct Changes {
    noted: Mutex<HashMap<WorktreeId, Noted>>,
    noticed: Notify,
}

impl Changes {
    /// Notes `path` changed in `worktree`'s copy; None when the change is
    /// unknown.
    fn note(&self, worktree: &WorktreeId, path: Option<String>) {
        let mut noted = self.noted.lock().unwrap_or_else(PoisonError::into_inner);
        let empty = || Noted::Paths(BTreeSet::new());
        noted
            .entry(worktree.clone())
            .or_insert_with(empty)
            .add(path);
        self.noticed.notify_one();
    }

    pub(super) async fn noticed(&self) {
        self.noticed.notified().await;
    }

    pub(super) fn take(&self) -> HashMap<WorktreeId, Noted> {
        let mut noted = self.noted.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *noted)
    }
}

/// Watchers of the synced copies, each noting its changes in `changes`.
pub(super) struct Watchers {
    changes: Arc<Changes>,
    watched: HashMap<WorktreeId, (PathBuf, RecommendedWatcher)>,
}

impl Watchers {
    pub(super) fn new(changes: Arc<Changes>) -> Self {
        let watched = HashMap::new();
        Self { changes, watched }
    }

    /// Watches each of `copies`, and stops watching any other.
    pub(super) fn follow(&mut self, copies: &[SyncedCopy]) {
        (self.watched).retain(|worktree, (path, _)| {
            (copies.iter()).any(|copy| copy.worktree == *worktree && copy.path == *path)
        });
        for copy in copies {
            if self.watched.contains_key(&copy.worktree) {
                continue;
            }
            match watch(&copy.path, copy.worktree.clone(), self.changes.clone()) {
                Ok(watcher) => {
                    let watching = (copy.path.clone(), watcher);
                    self.watched.insert(copy.worktree.clone(), watching);
                }
                Err(error) => {
                    crate::log!("worktree {} is not watched: {error:#}", copy.worktree);
                }
            }
        }
    }
}

fn watch(
    path: &Path,
    worktree: WorktreeId,
    changes: Arc<Changes>,
) -> notify::Result<RecommendedWatcher> {
    // FSEvents reports paths with their links resolved.
    let roots = [
        path.to_owned(),
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned()),
    ];
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else {
            // A watcher that lost events reports them as an error; a round
            // finds whatever they were.
            changes.note(&worktree, None);
            return;
        };
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        for changed in &event.paths {
            match inside(&roots, changed) {
                Inside::Copy(path) => changes.note(&worktree, Some(path)),
                Inside::Git => {}
                Inside::Unnamed => changes.note(&worktree, None),
            }
        }
    })?;
    watcher.watch(path, RecursiveMode::Recursive)?;
    Ok(watcher)
}

#[derive(Debug, PartialEq, Eq)]
enum Inside {
    /// A path of the copy, relative to it.
    Copy(String),
    /// The copy's Git files.
    Git,
    /// The copy itself, or a path outside it or not in UTF-8.
    Unnamed,
}

fn inside(roots: &[PathBuf], changed: &Path) -> Inside {
    let mut relative = roots
        .iter()
        .filter_map(|root| changed.strip_prefix(root).ok());
    let Some(relative) = relative.next() else {
        return Inside::Unnamed;
    };
    match (relative.components().next(), relative.to_str()) {
        (Some(first), _) if first == Component::Normal(".git".as_ref()) => Inside::Git,
        (Some(_), Some(path)) => Inside::Copy(path.to_owned()),
        _ => Inside::Unnamed,
    }
}

#[cfg(test)]
mod tests;
