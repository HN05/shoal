//! What the daemon's tests drive of the service directly: the steps of a
//! move they interrupt between, a repository made a contribution, and the
//! alerts about failing syncs.
use std::path::Path;

use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Repository;

use crate::{Repositories, daemon::Daemon};

impl Repositories {
    /// Mark the registered repository `id` a contribution, as `shoal
    /// contribute` registers one, and return it as it now stands.
    pub async fn mark_contribution(&self, id: &RepositoryId) -> Result<Repository> {
        let id = id.clone();
        self.store
            .write(move |tx| {
                let mut repository = crate::records::one(&tx.state(), &id)?;
                repository.contribution = true;
                crate::records::write(tx, &repository)?;
                Ok(repository)
            })
            .await
    }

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

    /// Record that the removal of the repository `id`, whose checkout has
    /// `identity`, removed its spaces and deletes its files, as a daemon
    /// that stopped during `shoal repo rm` leaves it.
    pub async fn begin_deleting_files(&self, id: &RepositoryId, identity: &str) -> Result<()> {
        let registry = self.claims.registry().await?;
        let run = crate::removal::RemovalRun {
            registry: &registry,
            unattended: false,
            foreign_worktrees: crate::ForeignWorktrees::Refuse,
        };
        self.record_removal(id, Some(identity), &[], run).await?;
        self.record_files_deleting(id, &registry).await
    }

    /// Tell the user about each sync that has failed long enough, as a
    /// background sync does after its own.
    pub async fn notify_failing_syncs_now(&self, daemon: &dyn Daemon) {
        self.notify_failing_syncs(daemon).await;
    }
}
