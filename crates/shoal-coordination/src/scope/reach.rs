//! The spaces a scope reaches. Another machine vouches for its own callers'
//! reach.
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use super::{Caller, Requester, ScopeRefusal};
use crate::config::permissions::{Acting, PermissionKey};
use crate::model::Space;

impl Coordination {
    /// The space whose subtree `caller`'s scope reaches; none when it
    /// reaches every space, as space 0's does, and one whose `any_space`
    /// permission is `direct`.
    pub async fn reach_root(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<Option<SpaceId>> {
        if let Some(vouched) = &caller.vouched {
            return Ok((!vouched.everywhere).then(|| caller.space_id.clone()));
        }
        let everywhere =
            caller.reaches_every_space() || self.any_space(daemon, caller).await? == Acting::Direct;
        Ok((!everywhere).then(|| caller.space_id.clone()))
    }

    /// The value of `caller`'s `any_space` permission, which its mode
    /// resolves in the global config for a chat without a repository.
    pub async fn any_space(&self, daemon: &dyn Daemon, caller: &Caller) -> Result<Acting> {
        let permissions = self.caller_permissions(daemon, caller, None).await?;
        Ok(permissions.acting(PermissionKey::AnySpace))
    }

    /// Whether `caller`'s scope reaches the space `id`, through the spaces
    /// above it on other machines too: below its own space, below a space
    /// an approval of its command let it reach, or anywhere as its
    /// `any_space` permission allows.
    pub async fn reaches(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
    ) -> Result<bool> {
        // Its own subtree first, which takes no permission to reach.
        if caller.reaches_every_space() || self.within_subtree(&caller.space_id, id).await? {
            return Ok(true);
        }
        for granted in caller.granted_reach() {
            if self.within_subtree(granted, id).await? {
                return Ok(true);
            }
        }
        let Some(root) = self.reach_root(daemon, caller).await? else {
            return Ok(true);
        };
        let ancestors = daemon.hub().ancestors_elsewhere(id).await;
        let mut roots = std::iter::once(&root).chain(caller.granted_reach());
        Ok(roots.any(|root| ancestors.contains(root)))
    }

    /// Refuse `caller` the space `selector` names unless its scope reaches
    /// it, before it asks approval for an action there; none names no space.
    pub async fn ensure_selected_reached(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: Option<&mut shoal_protocol::space_names::SpaceSelector>,
    ) -> Result<()> {
        match selector {
            Some(selector) => {
                self.ensure_reaches(daemon, caller, &daemon.spaces().space(selector).await?)
                    .await
            }
            None => Ok(()),
        }
    }

    /// Refuse `caller` the `space` its scope does not reach.
    pub async fn ensure_reaches(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &Space,
    ) -> Result<()> {
        match self.reaches(daemon, caller, &space.id).await? {
            true => Ok(()),
            false => Err(outside_scope(space).into()),
        }
    }

    /// The IDs of this machine's spaces `caller`'s scope reaches, through
    /// spaces on other machines too; none when it reaches every space.
    pub async fn reached_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<Option<Vec<SpaceId>>> {
        let Some(root) = self.reach_root(daemon, caller).await? else {
            return Ok(None);
        };
        let mut reached = Vec::new();
        for root in std::iter::once(&root).chain(caller.granted_reach()) {
            reached.extend(self.subtree(root).await?);
            // This machine's spaces below it through spaces elsewhere.
            for below in daemon.hub().reached_through_elsewhere(root).await {
                reached.extend(self.subtree(&below).await?);
            }
        }
        Ok(Some(reached))
    }
}

/// Why a scoped caller is refused `space`, which its scope does not reach.
pub fn outside_scope(space: &Space) -> OutsideScope {
    OutsideScope::named(&space.label())
}

/// The refusal of a space outside the caller's scope, which a caller whose
/// `any_space` permission is `propose` asks approval for instead.
#[derive(Debug)]
pub struct OutsideScope(String);

impl OutsideScope {
    /// The refusal of the space `named`, as the request named it.
    pub fn named(named: &impl std::fmt::Display) -> Self {
        Self(format!("space {named} is outside this space's scope"))
    }

    /// Whether `error` is such a refusal, or was caused by one, which a
    /// handler's [`ScopeRefusal`] may wrap.
    pub fn caused(error: &anyhow::Error) -> bool {
        error.chain().any(|cause| {
            cause.is::<Self>()
                || (cause.downcast_ref::<ScopeRefusal>())
                    .is_some_and(|refusal| Self::caused(&refusal.0))
        })
    }
}

impl std::fmt::Display for OutsideScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OutsideScope {}
