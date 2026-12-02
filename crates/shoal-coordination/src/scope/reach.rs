//! The spaces a scope reaches. Another machine vouches for its own callers'
//! reach.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;

use super::{Caller, Requester};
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
    /// above it on other machines too.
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
        match self.reach_root(daemon, caller).await? {
            Some(root) => Ok(daemon.hub().ancestors_elsewhere(id).await.contains(&root)),
            None => Ok(true),
        }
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
        ensure!(
            self.reaches(daemon, caller, &space.id).await?,
            "{}",
            outside_scope(space)
        );
        Ok(())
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
        let mut reached = self.subtree(&root).await?;
        // This machine's spaces below it through spaces elsewhere.
        for below in daemon.hub().reached_through_elsewhere(&root).await {
            reached.extend(self.subtree(&below).await?);
        }
        Ok(Some(reached))
    }
}

/// Why a scoped caller is refused `space`, which its scope does not reach.
pub fn outside_scope(space: &Space) -> String {
    format!("space {} is outside this space's scope", space.label())
}
