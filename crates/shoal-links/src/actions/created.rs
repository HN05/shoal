use shoal_store::Write;
use std::sync::Arc;

use anyhow::{Context, Result};
use shoal_daemon_base::events;
use shoal_forge_types::items::{
    change::ItemChange, item::Item, link::ItemKind, reference::ItemRef,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::{issue::Claim, pr::Action},
    model::{Actor, Relation, Workspace},
    space_names::SpaceSelector,
};

use crate::pull_head::ensure_branch_head;
use crate::{
    Links,
    assignment::Origin,
    daemon::Daemon,
    issue::{Assignment, Sharing},
    pr::WatchCheck,
};

impl Links {
    pub async fn link_open_pull(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        item: &Item,
    ) -> Result<()> {
        ensure_branch_head(workspace, item).await?;
        let watch = Action::Watch {
            url: item.url.clone().into(),
            title: Some(item.title.clone()),
        };
        let space = workspace.clone().into();
        (self.set_pr_gated(daemon, &space, watch, WatchCheck::Known(Origin::Existing)))
            .await
            .with_context(|| format!("{} is open, but linking it failed", item.url))
    }

    /// A removal that starts after the caller's check leaves the item
    /// unrecorded with a warning, so nothing fails once the item exists and a
    /// retry cannot create a duplicate.
    pub async fn keep_created(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &SpaceId,
        kind: ItemKind,
        item: &Item,
        link: bool,
        assigner: Actor,
    ) -> Result<(bool, Vec<String>)> {
        self.journal_created(space, kind, item).await?;
        let failure = match link {
            true => match (self.assign_created(daemon, space, kind, item, assigner)).await {
                Ok(warnings) => return Ok((true, warnings)),
                Err(error) => Some(error),
            },
            false => None,
        };
        if !self.record_created(space, kind, item).await? {
            return Ok((false, vec![removal_warning(&item.url)]));
        }
        match failure {
            Some(error) => {
                Err(error.context(format!("{} was opened, but linking it failed", item.url)))
            }
            None => Ok((false, Vec::new())),
        }
    }

    async fn journal_created(&self, space: &SpaceId, kind: ItemKind, item: &Item) -> Result<()> {
        let (id, url) = (space.to_owned(), item.url.clone());
        self.store
            .write(move |tx| events::record_item(tx, &id, kind, url.url(), ItemChange::Open))
            .await
            .with_context(|| format!("{} was opened, but recording it failed", item.url))
    }

    async fn assign_created(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &SpaceId,
        kind: ItemKind,
        item: &Item,
        assigner: Actor,
    ) -> Result<Vec<String>> {
        let url = item.url.clone();
        let (selector, title) = (SpaceSelector::id(space), Some(item.title.clone()));
        match kind {
            ItemKind::Issue => {
                let assignment = Assignment {
                    title,
                    assigner,
                    origin: Origin::Created,
                    sharing: Sharing::Asked(Claim::Sole),
                };
                (self.set_issue_gated(daemon, &selector, &url.into(), assignment)).await
            }
            ItemKind::Pr => {
                let watch = Action::Watch {
                    url: url.into(),
                    title,
                };
                let space = self.link_space(daemon, &selector).await?;
                (self.set_pr_gated(daemon, &space, watch, WatchCheck::Known(Origin::Created)))
                    .await?;
                Ok(Vec::new())
            }
        }
    }

    async fn record_created(
        self: &Arc<Self>,
        space: &SpaceId,
        kind: ItemKind,
        item: &Item,
    ) -> Result<bool> {
        let (id, url, title) = (space.to_owned(), item.url.clone(), item.title.clone());
        let links = self.clone();
        self.store
            .write(move |tx| record_opened(&links, tx, &id, kind, url.url(), &title))
            .await
            .with_context(|| format!("{} was opened, but recording it failed", item.url))
    }
}

fn record_opened(
    links: &Links,
    tx: &Write<'_>,
    id: &SpaceId,
    kind: ItemKind,
    url: &str,
    title: &str,
) -> Result<bool> {
    let recorded = links.records.spaces().accepts_links(&tx.read(), id)?;
    if recorded {
        links.record(tx, id, Relation::Opened, kind, url, Some(title))?;
    }
    Ok(recorded)
}

fn removal_warning(url: &ItemRef) -> String {
    format!("{url} was opened, but removal started first, so the workspace does not link it")
}
