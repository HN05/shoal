use anyhow::Result;
use shoal_forge_types::{
    ForgeRepo,
    items::{action::same_label, item::Item},
};
use shoal_ids::repository_ids::RepositoryId;

use crate::{
    Links,
    daemon::Daemon,
    merge_queue::{
        committed::{QueueSettings, fetched_settings},
        queued::{queued_pr, queued_prs},
    },
};

impl Links {
    /// The numbers of the PRs the merge queue of `repository` holds, in
    /// queue order; none where its queue is off.
    pub async fn queued_pulls(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
    ) -> Result<Vec<u64>> {
        let Some((forge, queue)) = self.repository_queue(daemon, repository).await? else {
            return Ok(Vec::new());
        };
        let user = self.forges.user_account();
        let queued = queued_prs(&forge, &user, &queue.label).await?;
        Ok(queued.into_iter().map(|pr| pr.number).collect())
    }

    /// Whether the merge queue of `repository` holds the PR `item`.
    pub async fn pull_queued(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        item: &Item,
    ) -> Result<bool> {
        let Some((forge, queue)) = self.repository_queue(daemon, repository).await? else {
            return Ok(false);
        };
        // Folding case only spares a read: the label's history decides.
        let labelled = (item.labels.iter()).any(|label| same_label(label, &queue.label, true));
        if !labelled {
            return Ok(false);
        }
        let user = self.forges.user_account();
        let queued = queued_pr(&forge, &user, &queue.label, item.number).await?;
        Ok(queued.is_some())
    }

    async fn repository_queue(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
    ) -> Result<Option<(ForgeRepo, QueueSettings)>> {
        let checkout = daemon.repositories().repository(repository).await?.path;
        let Some(queue) = fetched_settings(&checkout).await? else {
            return Ok(None);
        };
        let forge = self.forges.origin_forge(&checkout).await?;
        Ok(Some((forge, queue)))
    }
}
