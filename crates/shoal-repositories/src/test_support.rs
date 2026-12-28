use std::path::Path;

use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Repository;

use crate::{Repositories, daemon::Daemon};

impl Repositories {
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

    pub async fn record_move_intent(
        &self,
        id: &RepositoryId,
        source: &Path,
        destination: &Path,
    ) -> Result<()> {
        let registry = self.claims.registry().await?;
        self.record_move(id, source, destination, &registry).await
    }

    pub async fn switch_move_records(&self, id: &RepositoryId) -> Result<()> {
        let registry = self.claims.registry().await?;
        self.switch_move(id, &registry).await
    }

    pub async fn begin_removal(&self, id: &RepositoryId) -> Result<()> {
        let registry = self.claims.registry().await?;
        let handovers = self.claims.handovers([]).await?;
        let run = crate::removal::RemovalRun {
            registry: &registry,
            handovers: handovers.authority(),
            unattended: false,
            foreign_worktrees: crate::ForeignWorktrees::Refuse,
        };
        self.record_removal(id, None, &[], run).await
    }

    /// As a daemon that stopped during `shoal repo rm` leaves it.
    pub async fn begin_deleting_files(&self, id: &RepositoryId, identity: &str) -> Result<()> {
        let registry = self.claims.registry().await?;
        let handovers = self.claims.handovers([]).await?;
        let run = crate::removal::RemovalRun {
            registry: &registry,
            handovers: handovers.authority(),
            unattended: false,
            foreign_worktrees: crate::ForeignWorktrees::Refuse,
        };
        self.record_removal(id, Some(identity), &[], run).await?;
        self.record_files_deleting(id, &registry).await
    }

    pub async fn notify_failing_syncs_now(&self, daemon: &dyn Daemon) {
        self.notify_failing_syncs(daemon).await;
    }
}
