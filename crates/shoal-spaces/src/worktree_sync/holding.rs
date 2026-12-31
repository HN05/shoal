//! The refs that keep what sync needs of a repository from Git's pruning:
//! the tree each record names, while the record lasts, and the saves a
//! replica kept aside, for the restore retention.
use std::path::Path;

use anyhow::Result;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::State;

use super::records;
use crate::git::{self, synced_files};
use crate::{Spaces, time::UnixTime};

const RECORDED: &str = "refs/shoal/sync/";
const KEPT: &str = "refs/shoal/kept/files/";

/// Which record of a worktree a ref holds the tree of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Record {
    Home,
    Replica,
}

impl Record {
    fn name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Replica => "replica",
        }
    }

    fn of(name: &str) -> Option<Self> {
        [Self::Home, Self::Replica]
            .into_iter()
            .find(|record| record.name() == name)
    }

    fn lasts(self, state: &State, worktree: &WorktreeId) -> bool {
        match self {
            Self::Home => records::home(state, worktree).is_some(),
            Self::Replica => records::replica(state, worktree).is_some(),
        }
    }
}

pub(super) fn recorded(worktree: &WorktreeId, record: Record) -> String {
    format!("{RECORDED}{worktree}/{}", record.name())
}

fn recorded_by(reference: &str) -> Option<(WorktreeId, Record)> {
    let (worktree, record) = reference.strip_prefix(RECORDED)?.split_once('/')?;
    Some((WorktreeId::from(worktree.to_owned()), Record::of(record)?))
}

/// The prefix of the refs that hold the saves kept aside from `worktree`.
pub(super) fn kept(worktree: &WorktreeId) -> String {
    format!("{KEPT}{worktree}/")
}

/// Keeps `tree`, which `record` of `worktree` is to name in place of
/// `before`. Run before the record is written, so a crash between them
/// leaves both trees held.
pub(super) async fn hold(
    path: &Path,
    (worktree, record): (&WorktreeId, Record),
    tree: &str,
    before: Option<&str>,
) -> Result<()> {
    synced_files::hold(path, &recorded(worktree, record), tree, before).await
}

impl Spaces {
    /// Drops the refs of `repo` that hold a record's tree once the record
    /// went, and those of saves kept aside before `before`. Answers whether
    /// it dropped any.
    pub(crate) async fn expire_sync_refs(&self, repo: &Path, before: UnixTime) -> Result<bool> {
        let mut dropped = false;
        for held in synced_files::held_refs(repo, RECORDED).await? {
            let Some((worktree, record)) = recorded_by(&held.reference) else {
                continue;
            };
            // A round holds a new tree before its record names it.
            let _syncing = self.syncing.hold(&worktree).await;
            if !record.lasts(&self.store.state(), &worktree) {
                dropped |= git::checkpoint::delete_at(repo, &held.reference, &held.commit).await?;
            }
        }
        for held in synced_files::held_refs(repo, KEPT).await? {
            if held.committed < before.seconds() {
                dropped |= git::checkpoint::delete_at(repo, &held.reference, &held.commit).await?;
            }
        }
        Ok(dropped)
    }
}

#[cfg(test)]
mod tests;
