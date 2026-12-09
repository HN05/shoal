//! The spaces a scope reaches. Another machine vouches for its own callers'
//! reach.
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use super::{Caller, Requester};
use crate::config::permissions::{Acting, PermissionKey};
use crate::model::Space;
use shoal_protocol::approvals::OutsideReach;

impl Coordination {
    /// The space whose subtree `caller`'s scope reaches; none when it
    /// reaches every space, as space 0's does, one whose `control_any_space`
    /// permission is `direct`, and one whose command an approval let reach
    /// space 0, whose subtree is every space.
    pub async fn reach_root(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<Option<SpaceId>> {
        if let Some(vouched) = &caller.vouched {
            return Ok((!vouched.everywhere).then(|| caller.space_id.clone()));
        }
        let everywhere = caller.controls_every_space()
            || caller.granted_reach().contains(&SpaceId::root())
            || self.control_any_space(daemon, caller).await? == Acting::Direct;
        Ok((!everywhere).then(|| caller.space_id.clone()))
    }

    /// `caller` without the spaces an approval let its command reach once its
    /// `control_any_space` permission no longer proposes, as a config change
    /// may revoke an approval's actions while its command runs.
    pub(super) async fn honoring_reach(
        &self,
        daemon: &dyn Daemon,
        mut caller: Caller,
    ) -> Result<Caller> {
        if caller.granted_reach().is_empty()
            || self.control_any_space(daemon, &caller).await? == Acting::Propose
        {
            return Ok(caller);
        }
        if let Some(grant) = &mut caller.granted {
            grant.reach.clear();
        }
        Ok(caller)
    }

    /// The value of `caller`'s `control_any_space` permission, which its mode
    /// resolves in the global config for a chat without a repository.
    pub async fn control_any_space(&self, daemon: &dyn Daemon, caller: &Caller) -> Result<Acting> {
        let permissions = self.caller_permissions(daemon, caller, None).await?;
        Ok(permissions.acting(PermissionKey::ControlAnySpace))
    }

    /// Whether `caller`'s scope reaches the space `id`, through the spaces
    /// above it on other machines too: below its own space, below a space
    /// an approval of its command let it reach, or anywhere as its
    /// `control_any_space` permission allows.
    pub async fn reaches(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
    ) -> Result<bool> {
        // Its own subtree first, which takes no permission to reach.
        if caller.controls_every_space() || self.within_subtree(&caller.space_id, id).await? {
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
        let message = unreached(&space.label());
        self.ensure_reaches_named(daemon, caller, &space.id, message)
            .await
    }

    /// Refuse `caller` what needs the space `id`, saying `message`, unless
    /// its scope reaches it: as one its command may ask to reach where its
    /// `control_any_space` permission proposes.
    pub async fn ensure_reaches_named(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        message: String,
    ) -> Result<()> {
        match self.reaches(daemon, caller, id).await? {
            true => Ok(()),
            false => Err(self.outside_scope(daemon, caller, id, message).await?),
        }
    }

    /// The refusal, saying `message`, of what needs the space `id`, which
    /// `caller`'s scope does not reach: one its command may ask to reach,
    /// naming the space by ID, where its `control_any_space` permission is
    /// `propose`.
    pub async fn outside_scope(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        message: String,
    ) -> Result<anyhow::Error> {
        Ok(match self.control_any_space(daemon, caller).await? {
            Acting::Propose => OutsideReach {
                spaces: vec![id.clone()],
                message: format!(
                    "{message}; its control_any_space permission asks approval to reach it"
                ),
            }
            .into(),
            Acting::Deny | Acting::Direct => anyhow::Error::msg(message),
        })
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

/// That the space a request names `named` is outside the caller's scope.
pub fn unreached(named: &impl std::fmt::Display) -> String {
    format!("space {named} is outside this space's scope")
}
