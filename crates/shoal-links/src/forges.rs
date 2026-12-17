use anyhow::{Context, Result};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        link::LinkKind,
        reference::{ItemInput, ItemRef},
    },
};
use shoal_git::origin_url;

use shoal_daemon_base::forge_access::ForgeAccess;

use crate::{Links, space::LinkSpace};

mod registered;

pub async fn of_space(forges: &ForgeAccess, space: &LinkSpace) -> Result<ForgeRepo> {
    forges.origin_forge(space.origin_path()).await
}

pub async fn named(forges: &ForgeAccess, own: ForgeRepo, named: Option<&str>) -> Result<ForgeRepo> {
    match named {
        Some(named) => forges.named_forge(&own, named).await,
        None => Ok(own),
    }
}

pub async fn of_input(forges: &ForgeAccess, input: &ItemInput) -> Result<Option<ForgeRepo>> {
    Ok(match input {
        ItemInput::Url(item) => Some(forges.item_forge(item).await?),
        ItemInput::Number(_) => None,
    })
}

impl Links {
    pub async fn pr_forge(
        &self,
        checkout: &std::path::Path,
        input: &ItemInput,
    ) -> Result<(ForgeRepo, ItemRef)> {
        let forge = (self.guarded_forge(checkout, "PR lookup needs an origin remote")).await?;
        let pull = ItemRef::in_repository(&forge, LinkKind::Pr, input)?;
        Ok((forge, pull))
    }

    pub async fn guarded_forge(
        &self,
        checkout: &std::path::Path,
        missing: &'static str,
    ) -> Result<ForgeRepo> {
        let remote = self
            .file_access
            .checked(&self.notifications, checkout, origin_url(checkout))
            .await?
            .context(missing)?;
        self.forges.forge(&remote).await
    }
}
