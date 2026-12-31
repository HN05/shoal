//! Saves a replica could not sync stay in its repository, where the spaces
//! that use it can restore them.
use std::path::Path;

use anyhow::Result;
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::alerts::AlertKind;

use super::files::{self, Contents};
use super::records::StoredReplicaSync;
use crate::git::synced_files::{self, Kept};
use crate::{Spaces, daemon::Daemon};

/// Why a replica's saves did not sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lost {
    /// The home changed the files first.
    HomeChanged,
    /// No space on this machine writes the replica.
    ReadOnly,
    /// The replica was made before its copies synced, so no save of it
    /// names a version of the home's files.
    MadeBeforeSync,
}

/// Alerts name at most this many files; the kept commit's message names
/// them all.
const MAX_NAMED: usize = 10;

/// Saves kept under a ref of their own.
pub(super) struct KeptSaves {
    kept: Kept,
    files: Vec<String>,
    /// Those of `files` the saves deleted, which the ref lacks.
    deleted: Vec<String>,
}

/// Keeps `lost` aside, on top of the files as the replica last took them.
pub(super) async fn keep_aside(
    path: &Path,
    synced: &StoredReplicaSync,
    lost: &Contents,
) -> Result<KeptSaves> {
    let tree = files::with(path, &synced.tree, lost).await?;
    let under = super::holding::kept(&synced.worktree_id);
    let files: Vec<String> = lost.keys().cloned().collect();
    let deleted = (lost.iter())
        .filter(|(_, content)| content.is_none())
        .map(|(file, _)| file.clone())
        .collect();
    let message = format!("Saves Shoal kept aside\n\n{}", files.join("\n"));
    let kept = synced_files::keep(path, &under, &tree, &message).await?;
    Ok(KeptSaves {
        kept,
        files,
        deleted,
    })
}

impl Spaces {
    /// Tells each space with access to the replica `worktree` which saves
    /// went aside and how to restore them.
    pub(super) async fn tell_kept(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        saves: &KeptSaves,
        lost: Lost,
    ) -> Result<()> {
        let (worktree, records) = (worktree.clone(), self.records.clone());
        let saves = (
            saves.kept.reference.clone(),
            saves.files.clone(),
            saves.deleted.clone(),
        );
        let told = (self.store)
            .write(move |tx| {
                let state = tx.state();
                let label = crate::accesses::records::label(&state, &worktree);
                let (reference, files, deleted) = &saves;
                let message = message(lost, &label, (files, deleted), reference);
                let alert = NewAlert::shoal(AlertKind::SavesKeptAside, About::default(), message);
                let accessors = crate::accesses::records::accessors(&state, &worktree);
                (accessors.into_iter()).try_fold(Default::default(), |told, access| {
                    let telling =
                        crate::alerting::tell_agent(tx, &*records, &access.space, &alert)?;
                    Ok(crate::follow_ups::FollowUps::and(told, telling))
                })
            })
            .await?;
        self.follow_up(daemon, told).await
    }
}

fn message(
    lost: Lost,
    label: &str,
    (files, deleted): (&[String], &[String]),
    reference: &str,
) -> String {
    let named_files = named(files);
    let why = match lost {
        Lost::HomeChanged => format!(
            "The home of {label} changed {named_files} before this machine's saves reached it."
        ),
        Lost::ReadOnly => format!(
            "{label} is read-only on this machine, so its saves to {named_files} did not sync."
        ),
        Lost::MadeBeforeSync => format!(
            "This machine made its replica of {label} before Shoal synced replicas, so its saves to {named_files} did not sync."
        ),
    };
    let mut message = format!(
        "{why} Shoal replaces the files with the home's content unless a file or directory blocks the path. Shoal kept the saves in {reference}. Restore a file with `git restore --source={reference} -- <file>`."
    );
    if !deleted.is_empty() {
        let deleted = named(deleted);
        message.push_str(&format!(
            " The ref lacks the files the saves deleted: {deleted}. Delete such a file to restore its save."
        ));
    }
    if files.len() > MAX_NAMED {
        message.push_str(&format!(" `git log -1 {reference}` lists every file."));
    }
    message
}

/// `files`, only the first of them by name when there are many.
fn named(files: &[String]) -> String {
    match files.len().checked_sub(MAX_NAMED) {
        None | Some(0) => files.join(", "),
        Some(more) => format!("{} and {more} more", files[..MAX_NAMED].join(", ")),
    }
}

#[cfg(test)]
mod tests;
