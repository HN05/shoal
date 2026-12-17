use anyhow::{Result, bail, ensure};
use shoal_daemon_base::forge_access::ForgeAccess;

use shoal_daemon_base::callers::{Caller, Requester};
use shoal_forge::transport::account::Account;
use shoal_forge_types::{
    ForgeRepo,
    items::{
        link::ItemKind,
        reference::{ItemInput, ItemRef},
    },
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::protocol::{ItemContext, RepoTarget};

use crate::{
    Links,
    daemon::Daemon,
    forges,
    place::{Access, Place},
};

pub const ELSEWHERE: &str = "agents change issues, PRs and CI runs only in \
     their own repository; ask the user to change those of another repository";

const NO_REPOSITORY: &str = "name the repository with --repo, or the item by its URL";

const CONFLICTING: &str = "the URL names another repository than --repo; leave out --repo";

pub struct ForgeTarget {
    pub origin: Option<Place>,
    forge: Result<ForgeRepo>,
    pub own: bool,
}

impl ForgeTarget {
    pub fn forge(&self) -> Result<&ForgeRepo> {
        (self.forge.as_ref()).map_err(|error| anyhow::anyhow!("{error:#}"))
    }

    pub fn into_forge(self) -> Result<ForgeRepo> {
        self.forge
    }

    pub fn own_place(&self) -> Option<&Place> {
        self.origin.as_ref().filter(|_| self.own)
    }
}

impl Links {
    pub async fn forge_target(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        named: Option<ForgeRepo>,
        access: Access,
        caller: &Caller,
    ) -> Result<ForgeTarget> {
        let origin = match &target.context {
            Some(context) => self.origin(daemon, context, access).await?,
            None => None,
        };
        let own_forge = match &origin {
            Some(place) => self.forges.origin_forge(place.origin_path()).await,
            None => Err(anyhow::anyhow!(NO_REPOSITORY)),
        };
        let (forge, own) = match (target.repository.as_deref(), named) {
            (None, None) => {
                ensure!(origin.is_some(), NO_REPOSITORY);
                (own_forge, true)
            }
            (Some(repository), named) => {
                let forge = target_named(&self.forges, own_forge.as_ref().ok(), repository);
                let forge = forge.await?;
                ensure!(named.is_none_or(|named| named == forge), CONFLICTING);
                let own = own_forge.as_ref().ok() == Some(&forge);
                (Ok(forge), own)
            }
            (None, Some(named)) => {
                let own = own_forge.as_ref().ok() == Some(&named);
                (Ok(named), own)
            }
        };
        ensure!(
            own || access == Access::Read || caller.changes_other_repositories(),
            ELSEWHERE
        );
        Ok(ForgeTarget { origin, forge, own })
    }

    pub async fn target_item(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: Option<ItemInput>,
        kind: ItemKind,
        access: Access,
        caller: &Caller,
    ) -> Result<(ForgeTarget, ItemRef)> {
        let named = match &input {
            Some(input) => forges::of_input(&self.forges, input).await?,
            None => None,
        };
        let target = (self.forge_target(daemon, target, named, access, caller)).await?;
        let space = target.own_place().and_then(Place::space_id).cloned();
        let item = self.named_or_linked(input, space.as_ref(), target.forge()?, kind);
        let item = item.await?;
        Ok((target, item))
    }

    pub fn target_account(&self, target: &ForgeTarget, access: Access, caller: &Caller) -> Account {
        match target.own_place() {
            Some(place) => self.place_account(place),
            None => self.elsewhere_account(access, caller),
        }
    }

    pub fn elsewhere_account(&self, access: Access, caller: &Caller) -> Account {
        match access {
            Access::Read => self.forges.account(caller.actor()),
            Access::Change => self.forges.user_account(),
        }
    }

    async fn origin(
        &self,
        daemon: &dyn Daemon,
        context: &ItemContext,
        access: Access,
    ) -> Result<Option<Place>> {
        if let ItemContext::Space {
            space,
            repository: None,
        } = context
            && daemon
                .spaces()
                .space(space)
                .await?
                .repository_id()
                .is_none()
        {
            return Ok(None);
        }
        self.place(daemon, context, access).await.map(Some)
    }
}

async fn target_named(
    forges: &ForgeAccess,
    own: Option<&ForgeRepo>,
    named: &str,
) -> Result<ForgeRepo> {
    match own {
        Some(own) => crate::forges::named(forges, own.clone(), Some(named)).await,
        None if ForgeRepo::named_by_url(named) => forges.forge(named).await,
        None => bail!(
            "{named} names a repository on the current repository's forge, and there is \
             none here; name it by its URL"
        ),
    }
}

impl Links {
    pub async fn named_or_linked(
        &self,
        named: Option<ItemInput>,
        space: Option<&SpaceId>,
        forge: &ForgeRepo,
        kind: ItemKind,
    ) -> Result<ItemRef> {
        match (named, space) {
            (Some(named), _) => ItemRef::in_repository(forge, kind.into(), &named),
            (None, Some(id)) => {
                let assigned = crate::linked::assigned_items(&self.store.state(), id, Some(kind))?;
                let linked = only_assigned(kind, assigned)?;
                linked.belongs_to(forge)?;
                Ok(linked)
            }
            (None, None) => bail!(NOTHING_LINKED),
        }
    }
}

pub const NOTHING_LINKED: &str =
    "outside a workspace or chat, nothing is linked; pass a number or URL";

fn only_assigned(kind: ItemKind, assigned: Vec<ItemRef>) -> Result<ItemRef> {
    let noun = kind.noun();
    match assigned.as_slice() {
        [url] => Ok(url.clone()),
        [] => bail!("no {noun} is linked; pass a number or URL"),
        _ => bail!("several {noun}s are linked; pass a number or URL"),
    }
}

#[cfg(test)]
mod tests;
