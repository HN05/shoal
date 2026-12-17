use std::collections::HashMap;

use anyhow::{Context, Result, bail};
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{repository::Selector, space_names::SpaceSelector};
use shoal_refs::CommitId;

use crate::{
    Reviews,
    daemon::Daemon,
    forge::items::reference::ItemRef,
    model::SpaceLinks,
    reviews::{Review, ReviewId, ReviewTarget},
    store,
};

impl Reviews {
    pub async fn review(&self, daemon: &dyn Daemon, id: ReviewId) -> Result<Review> {
        let mut review = self.stored(id).await?;
        annotate(daemon, std::slice::from_mut(&mut review)).await;
        Ok(review)
    }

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

    /// The newest review of the space `selector` names: a workspace's own,
    /// else, for a chat, the newest review of a PR the chat links in a
    /// workspace `caller` controls.
    pub async fn newest(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
    ) -> Result<ReviewId> {
        let space = daemon.spaces().selected_space(selector).await?;
        if space.worktree().is_some() {
            return Ok(self.latest(daemon, selector).await?.id);
        }
        let state = self.store.state();
        let workspaces = (self.records.spaces()).workspaces(&state, space.repository_id());
        let records = self.records.clone();
        let reviews = (self.store)
            .read(move |db| store::list(db, &*records, &workspaces))
            .await?;
        for review in of_linked_prs(&reviews, &space.links) {
            if daemon
                .scope()
                .controls(caller, &review.workspace_id)
                .await?
            {
                return Ok(review.id);
            }
        }
        bail!(
            "{} has no reviews of the PRs it links that it may publish",
            space.name
        )
    }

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

    pub async fn list(&self, daemon: &dyn Daemon, ids: Vec<SpaceId>) -> Result<Vec<Review>> {
        let records = self.records.clone();
        let mut reviews = (self.store)
            .read(move |db| store::list(db, &*records, &ids))
            .await?;
        annotate(daemon, &mut reviews).await;
        Ok(reviews)
    }

    pub async fn wait(&self, daemon: &dyn Daemon, id: ReviewId) -> Result<Review> {
        loop {
            let mut changes = store::completion::wait(&self.store, id).await?;
            let review = self.review(daemon, id).await?;
            if changes.drain().is_none() {
                return Ok(review);
            }
        }
    }

    pub async fn numbered(&self, workspace: SpaceId, number: u32) -> Result<Option<ReviewId>> {
        (self.store)
            .read(move |db| Ok(store::numbered(db.state(), &workspace, number)))
            .await
    }

    /// A space keeps its reviews once it becomes a chat.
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

    pub(crate) async fn stored(&self, id: ReviewId) -> Result<Review> {
        let review = self.load(id).await?;
        review.with_context(|| format!("review {id} does not exist"))
    }

    pub(crate) async fn load(&self, id: ReviewId) -> Result<Option<Review>> {
        let records = self.records.clone();
        (self.store)
            .read(move |db| store::load(db, &*records, id))
            .await
    }
}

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

/// A review of one commit of a series asked for the series' last commit.
fn is_outdated(review: &Review, head: &CommitId) -> bool {
    review.asked_head() != Some(head)
}

/// The reviews among `reviews` of a PR that `links` holds, in their order.
fn of_linked_prs<'a>(
    reviews: &'a [Review],
    links: &'a SpaceLinks,
) -> impl Iterator<Item = &'a Review> {
    let linked = |url: &ItemRef| links.prs.iter().any(|pr| pr.url == *url);
    (reviews.iter())
        .filter(move |review| matches!(&review.target, ReviewTarget::Pr { url, .. } if linked(url)))
}

#[cfg(test)]
mod tests;
