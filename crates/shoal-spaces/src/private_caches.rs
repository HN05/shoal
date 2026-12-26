//! The private copies of a repository's copy caches that each worktree
//! keeps, which go once the worktree's record does.
use anyhow::{Result, ensure};
use std::collections::BTreeSet;

use crate::daemon::Daemon;
use crate::{Spaces, log};
use shoal_core::caches::Layout;
use shoal_ids::worktree_ids::WorktreeId;

impl Spaces {
    /// Removing a worktree deletes its copies, but a removal that stops
    /// between the two leaves them for this sweep.
    pub async fn sweep_private_caches(&self, daemon: &dyn Daemon) -> Result<()> {
        let mut failed = Vec::new();
        for repo in daemon.repositories().all().await? {
            let layout = Layout::of(&repo);
            // List before reading the records: a worktree's copies are only
            // made once its record exists.
            let listed = shoal_core::fsutil::off_runtime::run({
                let layout = layout.clone();
                move || layout.private_worktrees()
            });
            let listed = match listed.await {
                Ok(listed) => listed,
                Err(error) => {
                    failed.push(format!("{}: {error:#}", repo.display_name()));
                    continue;
                }
            };
            let state = self.store.state();
            let recorded: BTreeSet<WorktreeId> =
                (shoal_store::spaces::worktree_ids_of(&state, &repo.id).into_iter()).collect();
            let orphans: Vec<WorktreeId> = (listed.into_iter())
                .filter(|worktree| !recorded.contains(worktree))
                .collect();
            for worktree in orphans {
                let layout = layout.clone();
                let removed = shoal_core::fsutil::off_runtime::run({
                    let worktree = worktree.clone();
                    move || layout.remove_private(&worktree)
                });
                match removed.await {
                    Ok(()) => log!("deleted the orphaned cache copies of worktree {worktree}"),
                    Err(error) => failed.push(format!("{}: {error:#}", repo.display_name())),
                }
            }
        }
        ensure!(failed.is_empty(), "{}", failed.join("; "));
        Ok(())
    }
}

#[cfg(test)]
mod tests;
