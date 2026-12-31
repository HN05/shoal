use anyhow::{Context, Result, ensure};
use shoal_forge_types::items::{
    link::{LinkKind, Selection},
    reference::{ItemInput, ItemRef},
};
use shoal_git::origin_url;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::model::Space;

use super::{
    activity::links_kind,
    followed::{LinkedItems, followed_items, shown_items},
};
use crate::{Links, daemon::Daemon, forges, space::LinkSpace};

pub const NO_LINKED_ITEMS: &str =
    "no linked items of the selected kind; register one with shoal link";

impl Links {
    pub async fn explicit_item(
        &self,
        checkout: &std::path::Path,
        selection: &Selection,
    ) -> Result<Option<ItemRef>> {
        let Some(input) = &selection.input else {
            return Ok(None);
        };
        let remote = origin_url(checkout)
            .await?
            .context("item lookup needs an origin remote")?;
        let forge = self.forges.forge(&remote).await?;
        let kind = selection.kind.context("explicit items need a kind")?;
        let named = match kind {
            LinkKind::Ci => forges::of_input(&self.forges, input).await?,
            LinkKind::Issue | LinkKind::Pr => None,
        };
        let item = ItemRef::in_repository(&named.unwrap_or(forge), kind, input)?;
        Ok(Some(item))
    }

    pub async fn watched_repository(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        selection: &Selection,
        named: Option<&RepositoryId>,
    ) -> Result<Option<RepositoryId>> {
        if space.repository_id().is_some() {
            ensure!(
                named.is_none(),
                "only a space without a repository names the repository of an item it watches"
            );
            return Ok(None);
        }
        let Some(input) = &selection.input else {
            ensure!(
                named.is_none(),
                "--repo names the repository of an item number, not of a kind"
            );
            return Ok(None);
        };
        let ItemInput::Url(item) = input else {
            let named = named.with_context(|| {
                format!(
                    "space {} has no repository of its own; name the item's repository with \
                     --repo or select the item by its URL",
                    space.name
                )
            })?;
            return Ok(Some(named.clone()));
        };
        let repository = self.item_repository(daemon, item).await?;
        ensure!(
            named.is_none_or(|named| *named == repository),
            "{item} is not in the repository --repo names"
        );
        Ok(Some(repository))
    }

    async fn item_repository(&self, daemon: &dyn Daemon, item: &ItemRef) -> Result<RepositoryId> {
        let repository = self.forges.item_forge(item).await?.repository_url();
        let registered = self.registered_named(daemon, Some(&repository)).await?;
        let registered = registered.with_context(|| {
            format!("{item} is in no registered repository; only those are read from a space without a repository")
        })?;
        Ok(registered.id)
    }

    pub async fn selected_items(
        &self,
        space: &LinkSpace,
        selection: &Selection,
    ) -> Result<Vec<ItemRef>> {
        let items = self.selection_items(space, selection, shown_items).await?;
        ensure!(
            !items.is_empty() || selection.kind.is_none(),
            "{NO_LINKED_ITEMS}"
        );
        Ok(items)
    }

    pub async fn watched_items(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        selection: &Selection,
    ) -> Result<Vec<ItemRef>> {
        let items = self
            .selection_items(space, selection, followed_items)
            .await?;
        if items.is_empty() && selection.input.is_none() {
            self.ensure_links_kind(daemon, &space.id, selection.kind)
                .await?;
        }
        Ok(items)
    }

    pub async fn ensure_links_kind(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        kind: Option<LinkKind>,
    ) -> Result<()> {
        let agents = daemon.agents().own_agents().await?;
        let (id, records) = (id.to_owned(), self.records.clone());
        let links = (self.store).read(move |read| links_kind(&*records, read, &id, kind, &agents));
        ensure!(links.await?, "{NO_LINKED_ITEMS}");
        Ok(())
    }

    pub async fn selection_items(
        &self,
        space: &LinkSpace,
        selection: &Selection,
        linked: LinkedItems,
    ) -> Result<Vec<ItemRef>> {
        if let Some(item) = self.explicit_item(space.origin_path(), selection).await? {
            return Ok(vec![item]);
        }
        linked(&self.store.state(), &space.id, selection.kind)
    }
}
