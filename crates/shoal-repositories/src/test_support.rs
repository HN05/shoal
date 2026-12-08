//! What the daemon's tests drive of the service directly: the steps of a
//! move they interrupt between, and the alerts about failing syncs.
use std::path::Path;

use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;

use crate::{Repositories, daemon::Daemon};

impl Repositories {
    /// Record the move of the repository `id` from `source` to
    /// `destination`, as a move does before its directory moves.
    pub async fn record_move_intent(
        &self,
        id: &RepositoryId,
        source: &Path,
        destination: &Path,
    ) -> Result<()> {
        let registry = self.claims.registry().await?;
        self.record_move(id, source, destination, &registry).await
    }

    /// Point the records at the move's destination, as a move does once
    /// its directory got there.
    pub async fn switch_move_records(&self, id: &RepositoryId) -> Result<()> {
        let registry = self.claims.registry().await?;
        self.switch_move(id, &registry).await
    }

    /// Record that the removal of the repository `id` began, as a removal
    /// does before it removes the repository's spaces.
    pub async fn begin_removal(&self, id: &RepositoryId) -> Result<()> {
        let registry = self.claims.registry().await?;
        let run = crate::removal::RemovalRun {
            registry: &registry,
            unattended: false,
            foreign_worktrees: crate::ForeignWorktrees::Refuse,
        };
        self.record_removal(id, None, &[], run).await
    }

    /// Tell the user about each sync that has failed long enough, as a
    /// background sync does after its own.
    pub async fn notify_failing_syncs_now(&self, daemon: &dyn Daemon) {
        self.notify_failing_syncs(daemon).await;
    }
}
