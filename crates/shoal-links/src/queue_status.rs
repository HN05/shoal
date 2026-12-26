use anyhow::Result;
use shoal_forge_types::{
    ForgeRepo,
    items::{action::same_label, item::Item},
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::status_lines::QueuePlace;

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
        let queued = queued_prs(&forge, &user, &queue.label).await?.complete()?;
        Ok(queued.into_iter().map(|pr| pr.number).collect())
    }

    /// Where the merge queue of `repository` holds the PR `item`, if it
    /// does: in the batch this machine's driver last verified, or queued.
    pub async fn pull_queue_place(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        item: &Item,
    ) -> Result<Option<QueuePlace>> {
        let Some((forge, queue)) = self.repository_queue(daemon, repository).await? else {
            return Ok(None);
        };
        // Folding case only spares a read: the label's history decides.
        let labelled = (item.labels.iter()).any(|label| same_label(label, &queue.label, true));
        if !labelled {
            return Ok(None);
        }
        let user = self.forges.user_account();
        if queued_pr(&forge, &user, &queue.label, item.number)
            .await?
            .is_none()
        {
            return Ok(None);
        }
        Ok(Some(
            match self.in_merge_queue_batch(repository, item.number) {
                true => QueuePlace::InBatch,
                false => QueuePlace::Queued,
            },
        ))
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
