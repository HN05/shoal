use anyhow::Result;
use shoal_daemon_base::log;
use shoal_forge::{
    items::{
        create::{CreateRequests, Created},
        item::ItemRequests,
    },
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    items::{create::NewPull, item::Item, link::ItemKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_store::operations::OperationId;

use super::operation;
use super::record::PostedPull;
use crate::Links;

impl Links {
    /// The PR opening `opening` that a request to open `workspace`'s PR
    /// names, where it runs for that workspace, and the PR an earlier
    /// attempt at its opening step posted.
    pub(crate) fn carried_opening(
        &self,
        opening: Option<OperationId>,
        workspace: &SpaceId,
    ) -> Result<(Option<OperationId>, Option<PostedPull>)> {
        let Some(id) = opening else {
            return Ok((None, None));
        };
        let record = operation::of_workspace(&self.store.state(), id, workspace)?;
        Ok(record.map_or((None, None), |record| (Some(id), record.posted)))
    }

    /// Open `pull`. The PR opening `opening` records the posted PR before
    /// the edit that finishes it starts.
    pub(crate) async fn create_pull(
        &self,
        forge: &ForgeRepo,
        account: &Account,
        pull: &NewPull,
        opening: Option<OperationId>,
    ) -> Result<Created> {
        let Some(id) = opening else {
            return forge.create_pull(account, pull).await;
        };
        let (item, follow_up) = forge.post_pull(account, pull).await?;
        let posted = PostedPull {
            number: item.number,
            body: pull.body.clone(),
            unfinished: Some(follow_up),
        };
        self.keep_posted_pull(id, posted.clone()).await;
        Ok((self.finish_posted_pull(forge, account, id, item, posted)).await)
    }

    /// Finish the PR `posted`, which an earlier attempt at the PR opening
    /// `id` posted.
    pub(crate) async fn resume_posted_pull(
        &self,
        forge: &ForgeRepo,
        account: &Account,
        id: OperationId,
        posted: PostedPull,
    ) -> Result<Created> {
        let item = (forge.read(account, ItemKind::Pr, posted.number).await?).item;
        Ok((self.finish_posted_pull(forge, account, id, item, posted)).await)
    }

    /// Apply the edit `posted` still waits for to `item`, the PR that the
    /// PR opening `id` posted, and record that the forge took it.
    async fn finish_posted_pull(
        &self,
        forge: &ForgeRepo,
        account: &Account,
        id: OperationId,
        item: Item,
        posted: PostedPull,
    ) -> Created {
        let Some(edit) = &posted.unfinished else {
            let unfinished = None;
            return Created { item, unfinished };
        };
        let created = forge.finish_posted(account, item, edit).await;
        if created.unfinished.is_none() {
            let unfinished = None;
            (self.keep_posted_pull(
                id,
                PostedPull {
                    unfinished,
                    ..posted
                },
            ))
            .await;
        }
        created
    }

    /// The PR exists whether or not its record is kept, so a failed write
    /// only costs a resumed opening the edit that finishes the PR.
    async fn keep_posted_pull(&self, id: OperationId, posted: PostedPull) {
        let number = posted.number;
        let kept = (self.store)
            .write(move |tx| operation::keep_posted(tx, id, posted))
            .await;
        if let Err(error) = kept {
            log!("PR opening {id} did not record PR {number}: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests;
