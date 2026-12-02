//! The store's rows of what each space saved for `shoal resume`: one for each
//! stopped agent and last session its files keep. The execution wrapper and
//! `shoal resume` change those files in their own processes, so the daemon
//! records a space's rows anew from its files wherever they may have changed.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use std::path::PathBuf;

use anyhow::Result;

use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery::{self, Saved, SavedExt as _, SavedFile};
use crate::log;

impl Agents {
    /// The stopped agents and then the last sessions the store records of
    /// the space.
    pub async fn saved_files(&self, space: &SpaceId) -> Result<Vec<SavedFile>> {
        let space = space.clone();
        (self.store)
            .read(move |db| rows::of_space(db, &space))
            .await
    }

    /// What the space saved: the agents the store records, as their files
    /// keep them, and its stopped commands.
    pub async fn saved(&self, space: &SpaceId) -> Result<Saved> {
        let listed = self.saved_files(space).await?;
        Saved::listed(&self.paths, space, &listed)
    }

    /// Record anew what the space's files save. A failure leaves the rows as
    /// they were until the space's next record, or the next startup.
    pub async fn record_saved(&self, space: &SpaceId) {
        self.record_saved_without(space, &[]).await;
    }

    /// Record anew what the space's files save, leaving out the files at
    /// `consumed`, which a restore that started consumes.
    pub async fn record_saved_without(&self, space: &SpaceId, consumed: &[PathBuf]) {
        if let Err(error) = self.try_record_saved(space, consumed).await {
            log!("saved agents of {space} not recorded: {error:#}");
        }
    }

    /// Record anew what the space of the running agent `execution` saved.
    pub async fn record_saved_of(&self, execution: &ExecutionId) {
        let space = (self.executions)
            .with_agent(execution, |agent| agent.workspace_id.clone())
            .await;
        if let Some(space) = space {
            self.record_saved(&space).await;
        }
    }

    /// Record anew what the existing space `selector` names saved.
    pub async fn record_saved_of_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<()> {
        let space = daemon.spaces().space(selector).await?;
        self.try_record_saved(&space.id, &[]).await
    }

    async fn try_record_saved(&self, space: &SpaceId, consumed: &[PathBuf]) -> Result<()> {
        let _gate = self.gates.lock_saved(space).await;
        let mut files = recovery::saved_files(&self.paths, space)?;
        files.retain(|file| !consumed.contains(&file.path(&self.paths, space)));
        let space = space.clone();
        let follow_ups = (self.store)
            .write(move |db| rows::replace(db, &space, &files))
            .await?;
        self.follow_up(follow_ups);
        Ok(())
    }

    /// Record what every space's files save, which a wrapper may have changed
    /// while no daemon ran, such as when the system shut down.
    pub async fn record_all_saved(&self) -> Result<()> {
        let spaces = self.store.read(shoal_store::spaces::all_facts).await?;
        for space in spaces {
            self.try_record_saved(&space.id, &[]).await?;
        }
        Ok(())
    }
}

pub mod rows;

#[cfg(test)]
mod tests;
