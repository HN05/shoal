//! Where a request about issues, PRs or CI runs acts when it names no space,
//! which the CLI and the public API decide alike from what the caller is
//! and where it runs. A request that names a space acts from that space.

use anyhow::{Context as _, Result};

use crate::{
    forge::items::reference::ItemRef,
    model::Repository,
    protocol::ItemContext,
    repository::{self, NotRegistered, Origins, Selector},
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::space_names::SpaceSelector;

/// Who asks about items, with the space or registered checkout it acts in
/// without naming one, if any.
#[derive(Debug, Clone, PartialEq)]
pub enum Caller {
    User {
        current: Option<ItemContext>,
    },
    /// A space's own process, which reaches other repositories only through
    /// its space, as the daemon permits.
    Scoped {
        current: Option<ItemContext>,
    },
    /// A chat without a repository, which acts in each registered
    /// repository's checkout as its own.
    ChatOutsideRepositories {
        chat: SpaceSelector,
    },
}

/// Where a request that names no repository acts.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemPlace {
    Known(ItemContext),
    /// In the checkout of the registered repository the item's URL names,
    /// else `otherwise`.
    ItemCheckout {
        otherwise: Option<ItemContext>,
    },
}

impl Caller {
    fn current(&self) -> Option<ItemContext> {
        match self {
            Self::User { current } | Self::Scoped { current } => current.clone(),
            Self::ChatOutsideRepositories { chat } => Some(ItemContext::space(chat.clone())),
        }
    }

    /// Where a request acts that names no space and the registered
    /// repository `registered`: from the repository's checkout, except
    /// for a scoped caller, which acts where it runs.
    pub fn registered_context(&self, registered: RepositoryId) -> Option<ItemContext> {
        match self {
            Self::Scoped { current } => current.clone(),
            _ => Some(ItemContext::Checkout(registered)),
        }
    }

    /// Where a request acts that names no space and no repository.
    pub fn item_place(&self) -> ItemPlace {
        match (self, self.current()) {
            (Self::ChatOutsideRepositories { .. }, otherwise) => {
                ItemPlace::ItemCheckout { otherwise }
            }
            (_, Some(current)) => ItemPlace::Known(current),
            (_, None) => ItemPlace::ItemCheckout { otherwise: None },
        }
    }
}

/// The registered repository `selector`, parsed from `named`, names, with
/// its origin, which names it to its forge; none where no registered
/// repository matches.
pub async fn registered_origin(
    repos: &[Repository],
    named: &str,
    selector: Selector,
    origins: &Origins,
) -> Result<Option<(Repository, String)>> {
    let checkout = match repository::select(repos, selector, origins).await {
        Ok(checkout) => checkout,
        Err(error) if NotRegistered::refused(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    let origin = origins.checkout_url(&checkout.path).await?;
    let origin = origin
        .with_context(|| format!("{named} has no origin remote, so it has no forge to act on"))?;
    Ok(Some((checkout.clone(), origin)))
}

/// The checkout of the registered repository the item's URL names.
pub async fn item_checkout(
    repos: &[Repository],
    item: &ItemRef,
    origins: &Origins,
) -> Result<Option<ItemContext>> {
    let registered = repository::registered_for_item(repos, item, origins).await?;
    Ok(registered.map(|repo| ItemContext::Checkout(repo.id.clone())))
}

#[cfg(test)]
mod tests;
