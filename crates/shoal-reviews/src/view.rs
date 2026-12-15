//! Reviews as requests read them, each marked outdated once its
//! workspace's HEAD has moved past it.
use std::collections::HashMap;

use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{repository::Selector, space_names::SpaceSelector};
use shoal_refs::CommitId;

use crate::{
    Reviews,
    daemon::Daemon,
    reviews::{Review, ReviewId},
    store,
};

impl Reviews {
    /// Review `id` in full, marked outdated once its workspace's HEAD moved.
    pub async fn review(&self, daemon: &dyn Daemon, id: ReviewId) -> Result<Review> {
        let mut review = self.stored(id).await?;
        annotate(daemon, std::slice::from_mut(&mut review)).await;
        Ok(review)
    }

    /// The workspace's newest review.
    pub async fn latest(&self, daemon: &dyn Daemon, selector: &SpaceSelector) -> Result<Review> {
        let workspace = daemon.spaces().workspace(selector).await?;
        let (id, records) = (workspace.id.clone(), self.records.clone());
        let latest = (self.store)
            .read(move |db| store::latest(db, &*records, &id))
            .await?;
        let mut review = latest.with_context(|| {
            format!(
                "{} has no reviews; request one with shoal review request",
                workspace.name
            )
        })?;
        annotate(daemon, std::slice::from_mut(&mut review)).await;
        Ok(review)
    }

    /// The workspaces whose reviews a listing shows: the one named, else the
    /// repository's, else every workspace.
    pub async fn workspaces(
        &self,
        daemon: &dyn Daemon,
        workspace: Option<&SpaceSelector>,
        repository: Option<Selector>,
    ) -> Result<Vec<SpaceId>> {
        if let Some(workspace) = workspace {
            return Ok(vec![daemon.spaces().workspace(workspace).await?.id]);
        }
        let repository = match repository {
            Some(repository) => Some(
                daemon
                    .repositories()
                    .select_repository(repository)
                    .await?
                    .id,
            ),
            None => None,
        };
        let state = self.store.state();
        Ok(self
            .records
            .spaces()
            .workspaces(&state, repository.as_ref()))
    }

    /// The reviews of the workspaces `ids`, newest first.
    pub async fn list(&self, daemon: &dyn Daemon, ids: Vec<SpaceId>) -> Result<Vec<Review>> {
        let records = self.records.clone();
        let mut reviews = (self.store)
            .read(move |db| store::list(db, &*records, &ids))
            .await?;
        annotate(daemon, &mut reviews).await;
        Ok(reviews)
    }

    /// Review `id` once it has ended, and for a review of one commit of a
    /// series, once every review of the series has.
    pub async fn wait(&self, daemon: &dyn Daemon, id: ReviewId) -> Result<Review> {
        let mut changed = self.store.watch_changes();
        loop {
            let review = self.review(daemon, id).await?;
            if !review.state.is_active() && self.series_ended(&review).await? {
                return Ok(review);
            }
            changed.changed().await.context("the daemon is stopping")?;
        }
    }

    /// Whether every review of the series `review` is one commit of has
    /// ended; true for a review of a whole change.
    async fn series_ended(&self, review: &Review) -> Result<bool> {
        let Some(part) = &review.part else {
            return Ok(true);
        };
        let (records, lead) = (self.records.clone(), part.lead);
        let series = (self.store)
            .read(move |db| store::series_of(db, &*records, lead))
            .await?;
        Ok(series.iter().all(|review| !review.state.is_active()))
    }

    /// The review numbered `number` among the workspace `workspace`'s,
    /// none where it has no such review.
    pub async fn numbered(&self, workspace: SpaceId, number: u32) -> Result<Option<ReviewId>> {
        (self.store)
            .read(move |db| Ok(store::numbered(db.state(), &workspace, number)))
            .await
    }

    /// The review numbered `number` in the space `selector` names, which
    /// keeps its reviews once it becomes a chat.
    pub async fn by_number(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        number: u32,
    ) -> Result<ReviewId> {
        let space = daemon.spaces().selected_space(selector).await?;
        let found = self.numbered(space.id.clone(), number).await?;
        found.with_context(|| format!("{} has no review{number}", space.name))
    }

    /// Review `id` as stored, without what its workspace says of it.
    pub(crate) async fn stored(&self, id: ReviewId) -> Result<Review> {
        let review = self.load(id).await?;
        review.with_context(|| format!("review {id} does not exist"))
    }

    /// Review `id` as stored, while it and its workspace exist.
    pub(crate) async fn load(&self, id: ReviewId) -> Result<Option<Review>> {
        let records = self.records.clone();
        (self.store)
            .read(move |db| store::load(db, &*records, id))
            .await
    }
}

/// Mark each review whose workspace's HEAD has moved past it as outdated;
/// HEAD that cannot be read leaves it unknown.
pub(crate) async fn annotate(daemon: &dyn Daemon, reviews: &mut [Review]) {
    let mut heads = HashMap::new();
    for review in reviews.iter_mut() {
        if review.asked_head().is_none() {
            continue;
        }
        if !heads.contains_key(&review.workspace_id) {
            let head = match daemon.spaces().workspace_by_id(&review.workspace_id).await {
                Ok(workspace) => daemon.worktrees().head(&workspace).await.ok(),
                Err(_) => None,
            };
            heads.insert(review.workspace_id.clone(), head);
        }
        review.outdated = heads[&review.workspace_id]
            .as_ref()
            .map(|head| is_outdated(review, head));
    }
}

/// Whether `review` is outdated at the workspace's `head`: HEAD has moved
/// past the commit its request asked for, which for a review of one commit
/// of a series is the series' last.
fn is_outdated(review: &Review, head: &CommitId) -> bool {
    review.asked_head() != Some(head)
}

#[cfg(test)]
mod tests;
