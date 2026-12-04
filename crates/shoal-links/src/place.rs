//! Where a request about issues, PRs and CI runs comes from: a space or a
//! registered checkout.
use shoal_daemon_base::forge_access::ForgeAccess;
use std::path::Path;

use anyhow::{Result, bail};
use shoal_forge_types::ForgeRepo;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    model::{Repository, Space, Workspace},
    protocol::ItemContext,
    space_names::SpaceSelector,
};

use crate::{Links, daemon::Daemon, space::LinkSpace};

/// Whether a request only reads what it acts on or changes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Change,
}

/// Where a request about a repository's items runs: a space, acting in the
/// repository whose checkout or worktree's `origin` gives its forge, or the
/// registered checkout of a repository without one.
pub enum Place {
    Space(Box<LinkSpace>),
    Checkout(Repository),
}

impl Place {
    /// The workspace the place is, which records the changes it makes.
    pub fn workspace(&self) -> Option<Workspace> {
        match self {
            Self::Space(space) => space.to_workspace(),
            Self::Checkout(_) => None,
        }
    }

    /// The repository it acts in.
    pub fn repository_id(&self) -> &RepositoryId {
        match self {
            Self::Space(space) => space.repository_id(),
            Self::Checkout(checkout) => &checkout.id,
        }
    }

    /// The directory whose `origin` names the place's repository.
    pub fn origin_path(&self) -> &Path {
        match self {
            Self::Space(space) => space.origin_path(),
            Self::Checkout(checkout) => &checkout.path,
        }
    }

    /// The workspace or chat the place is.
    pub fn space(&self) -> Option<&LinkSpace> {
        match self {
            Self::Space(space) => Some(space),
            Self::Checkout(_) => None,
        }
    }

    /// The forge of the place's `origin`.
    pub async fn forge(&self, forges: &ForgeAccess) -> Result<ForgeRepo> {
        match self {
            Self::Space(space) => crate::forges::of_space(forges, space).await,
            Self::Checkout(checkout) => forges.checkout_forge(checkout).await,
        }
    }

    /// The workspace or chat, whose linked items a request may default to
    /// and which records the changes it makes.
    pub fn space_id(&self) -> Option<&SpaceId> {
        match self {
            Self::Space(space) => Some(&space.id),
            Self::Checkout(_) => None,
        }
    }
}

impl Links {
    /// Where `context` runs, with a workspace's worktree verified. Only a
    /// chat without a repository acts in another's checkout, and only while
    /// it runs, though a stopped chat still reads its links in its
    /// repository's checkout.
    pub async fn place(
        &self,
        daemon: &dyn Daemon,
        context: &ItemContext,
        access: Access,
    ) -> Result<Place> {
        match context {
            ItemContext::Checkout(repository) => Ok(Place::Checkout(
                daemon.repositories().repository(repository).await?,
            )),
            ItemContext::Space { .. } => {
                let space = self.context_space(daemon, context).await?;
                daemon.spaces().verify_space(&space).await?;
                anyhow::ensure!(
                    access == Access::Read || space.keeps_links() || space.space_state.live(),
                    "no running chat {}",
                    space.name
                );
                Ok(Place::Space(Box::new(space)))
            }
        }
    }
}

impl Links {
    /// The workspace or running chat `selector` names, by ID or name.
    pub async fn link_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<LinkSpace> {
        self.own_link_space(daemon, daemon.spaces().space(selector).await?)
            .await
    }

    /// `space` acting in its own repository, reading its `origin` in the
    /// registered checkout while its worktree is still to be created.
    pub async fn own_link_space(&self, daemon: &dyn Daemon, space: Space) -> Result<LinkSpace> {
        let pending = (space.worktree()).is_some_and(|worktree| worktree.checkout.is_pending());
        let linked = LinkSpace::own(space)?;
        if !pending {
            return Ok(linked);
        }
        let checkout = daemon.repositories().repository(linked.repository_id());
        let checkout = checkout.await?.path;
        Ok(linked.origin_in(checkout))
    }

    /// The space `context` names, a workspace or a chat, acting in its own
    /// repository or, for a chat without one, in the registered repository
    /// it names; a registered checkout is none.
    pub async fn context_space(
        &self,
        daemon: &dyn Daemon,
        context: &ItemContext,
    ) -> Result<LinkSpace> {
        match context {
            ItemContext::Space {
                space,
                repository: None,
            } => self.link_space(daemon, space).await,
            ItemContext::Space {
                space,
                repository: Some(repository),
            } => {
                let space = daemon.spaces().space(space).await?;
                self.space_acting_in(daemon, space, repository).await
            }
            ItemContext::Checkout(_) => bail!("a registered checkout is no space"),
        }
    }

    /// The space `id`, while it exists, acting in the registered repository
    /// `repository` when it is a chat without a repository.
    pub async fn find_link_space(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<LinkSpace>> {
        let Some(space) = daemon.spaces().find_space(id).await? else {
            return Ok(None);
        };
        let outside = space.repository_id().is_none();
        let found = match repository.filter(|_| outside) {
            Some(repository) => self.space_acting_in(daemon, space, repository).await,
            None => self.own_link_space(daemon, space).await,
        };
        found.map(Some)
    }

    /// `space` acting in the registered repository `repository`: its own,
    /// or for a space without one, a chat, any, which then counts as its
    /// own. A space with a repository acts only in that one.
    async fn space_acting_in(
        &self,
        daemon: &dyn Daemon,
        space: Space,
        repository: &RepositoryId,
    ) -> Result<LinkSpace> {
        match space.repository_id() {
            Some(own) => {
                anyhow::ensure!(
                    own == repository,
                    "space {} acts only in its own repository",
                    space.name
                );
                self.own_link_space(daemon, space).await
            }
            None => Ok(LinkSpace::acting_in(
                space,
                daemon.repositories().repository(repository).await?,
            )),
        }
    }
}

#[cfg(test)]
mod tests;
