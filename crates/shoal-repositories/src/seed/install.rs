//! Installing staged outputs in a workspace's worktree, whose owner may save
//! files at any time.
use std::{
    collections::{BTreeMap, HashSet},
    fs::Metadata,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use anyhow::Result;
use shoal_protocol::{model::Workspace, state::WorkspaceState};

use super::{Snapshot, restore_times};
use crate::daemon::Daemon;

/// Run `install` while no other operation may remove, move or update the
/// workspace. `None` without running it where the workspace was not ready.
pub(super) async fn while_updating<T>(
    daemon: &dyn Daemon,
    ws: &Workspace,
    install: impl Future<Output = Result<T>>,
) -> Result<Option<T>> {
    let worktrees = daemon.worktrees();
    let reservation = worktrees
        .reserve_lifecycle(&ws.id, WorkspaceState::Updating)
        .await?;
    let result = match reservation.previous() {
        WorkspaceState::Ready => install.await.map(Some),
        _ => Ok(None),
    };
    worktrees
        .release_lifecycle(reservation, ws.error.clone())
        .await?;
    result
}

/// When a file last changed, by the clock that stamps files. Unlike a
/// modification time, no program can set it back.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ChangeTime(i64, i64);

impl ChangeTime {
    pub fn of(metadata: &Metadata) -> Self {
        Self(metadata.ctime(), metadata.ctime_nsec())
    }
}

/// The files of a worktree that differ from a snapshot's commit.
pub(super) struct Listed {
    /// Taken before the listing, which may miss later changes.
    pub began: ChangeTime,
    pub changed: HashSet<String>,
}

/// The times that a worktree's unchanged files get back once it has a
/// snapshot's outputs.
pub(super) struct Dates {
    root: PathBuf,
    began: ChangeTime,
    times: BTreeMap<String, (u64, u32)>,
    outputs: Vec<String>,
}

impl Dates {
    /// Give the changed files the current time. Before the outputs arrive, so
    /// an interruption can only cause extra rebuilding.
    pub fn touch_changed(snapshot: &Snapshot, root: &Path, listed: &Listed) -> Result<Self> {
        snapshot.touch_changes(root, &listed.changed)?;
        let stale = snapshot.stale(&listed.changed);
        let times = (snapshot.times.iter())
            .filter(|(entry, ..)| !stale.contains(entry.as_str()))
            .filter(|(entry, ..)| {
                let metadata = root.join(entry).symlink_metadata();
                metadata.is_ok_and(|metadata| ChangeTime::of(&metadata) < listed.began)
            })
            .map(|(entry, seconds, nanos)| (entry.clone(), (*seconds, *nanos)))
            .collect();
        Ok(Self {
            root: root.to_owned(),
            began: listed.began,
            times,
            outputs: snapshot.paths.clone(),
        })
    }

    /// Give the other files the times the snapshot records, except those
    /// changed since the listing began.
    pub fn restore(self) -> Result<()> {
        let times = (self.times.iter()).map(|(entry, time)| (entry.as_str(), *time));
        restore_times(&self.root, times.collect(), |entry, metadata| {
            ChangeTime::of(metadata) < self.began || self.holds_output(entry)
        })
    }

    /// Installing an output changes the directories that hold it.
    fn holds_output(&self, entry: &str) -> bool {
        (self.outputs.iter()).any(|output| Path::new(output).starts_with(entry))
    }
}

#[cfg(test)]
mod tests;
