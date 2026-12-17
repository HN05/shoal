use crate::{
    Spaces,
    daemon::Daemon,
    model::RemovedSpace,
    scope::{Caller, Requester},
};
use anyhow::{Context, Result};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{approvals::OutsideReach, space_names::SpaceSelector};

impl Spaces {
    /// Those [`Self::scoped_restore_refusal`] lets `caller` restore.
    pub async fn restorable_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<Vec<RemovedSpace>> {
        let removed = self.removed_spaces().await?;
        let mut restorable = Vec::new();
        for space in removed {
            if self
                .scoped_restore_refusal(daemon, &space, caller)
                .await?
                .is_none()
            {
                restorable.push(space);
            }
        }
        Ok(restorable)
    }

    /// By ID.
    pub async fn removed_space(&self, selector: &SpaceSelector) -> Result<RemovedSpace> {
        (self.removed_spaces().await?.into_iter())
            .find(|removed| selector.given_id() == Some(&removed.space_id))
            .with_context(|| {
                format!("cannot restore {selector}. Run shoal restore to list available spaces")
            })
    }

    pub async fn ensure_restorable_by(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        caller: &Caller,
    ) -> Result<()> {
        let removed = self.restorable_space(daemon, selector).await?;
        self.ensure_may_restore(daemon, &removed, caller).await
    }

    pub async fn ensure_may_restore(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        caller: &Caller,
    ) -> Result<()> {
        match self.scoped_restore_refusal(daemon, removed, caller).await? {
            Some(refusal) => Err(refusal),
            None => Ok(()),
        }
    }

    /// Refuses a restore `caller`'s scope does not allow: its place, and a
    /// chat's worktree and permissions. The spaces outside the scope are
    /// refused together, so that its command asks to reach them at once.
    async fn scoped_restore_refusal(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        caller: &Caller,
    ) -> Result<Option<anyhow::Error>> {
        if caller.restores_at_top_level() {
            return Ok(None);
        }
        let placed = self.scoped_place_refusal(daemon, removed, caller).await?;
        let narrowed = self
            .scoped_narrowing_refusal(daemon, removed, caller)
            .await?;
        let refusals = [placed, narrowed].into_iter().flatten().map(Err);
        Ok(OutsideReach::together(refusals).err())
    }

    /// The restore puts the space below its recorded parent, space 0 for a
    /// top-level one. It is refused when that space is gone or outside the
    /// caller's scope, which makes the restore the user's unless the
    /// caller's command may ask to reach it.
    async fn scoped_place_refusal(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        caller: &Caller,
    ) -> Result<Option<anyhow::Error>> {
        let name = &removed.name;
        let parent = &removed.parent;
        if parent.id.is_root() {
            let message = format!("{name} was at the top level, so restoring it is the user's");
            return self
                .unless_reached(daemon, caller, &parent.id, message)
                .await;
        }
        let here = self.find_space(&parent.id).await?;
        if here.is_none() && daemon.hub().space_elsewhere(&parent.id).await.is_some() {
            return match daemon
                .hub()
                .reaches_elsewhere(caller, &parent.id, Question::Control)
                .await?
            {
                true => Ok(None),
                false => {
                    let outside = outside_parent(name, &parent.name);
                    self.unless_reached(daemon, caller, &parent.id, outside)
                        .await
                }
            };
        }
        match here {
            None => Ok(Some(anyhow::anyhow!(
                "{name} was below {}, which is gone, so restoring it is the user's",
                parent.name
            ))),
            Some(_) => {
                let outside = outside_parent(name, &parent.name);
                self.unless_reached(daemon, caller, &parent.id, outside)
                    .await
            }
        }
    }

    /// The refusal, saying `message`, of what needs the space `id`, unless
    /// `caller`'s scope reaches it.
    async fn unless_reached(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        message: String,
    ) -> Result<Option<anyhow::Error>> {
        let coordination = daemon.coordination();
        if coordination
            .reaches(daemon.coordination_daemon(), caller, id, Question::Control)
            .await?
        {
            return Ok(None);
        }
        let refused = coordination.outside_scope(
            daemon.coordination_daemon(),
            caller,
            id,
            message,
            Question::Control,
        );
        Ok(Some(refused.await?))
    }

    /// Refuses a space the caller could not start: one with permissions its
    /// own space does not hold.
    async fn scoped_narrowing_refusal(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        caller: &Caller,
    ) -> Result<Option<anyhow::Error>> {
        let name = &removed.name;
        let repository = removed.repository_id.as_ref();
        let held = (daemon.coordination().ensure_caller_holds(
            daemon.coordination_daemon(),
            caller,
            &removed.narrowing,
            repository,
        ))
        .await;
        Ok(held.err().map(|error| {
            anyhow::anyhow!("{name} was given permissions this space does not hold: {error:#}")
        }))
    }
}

/// That `name` was below `parent`, which the caller's scope does not reach.
fn outside_parent(name: &impl std::fmt::Display, parent: &impl std::fmt::Display) -> String {
    format!("{name} was below {parent}, outside this space's scope, so restoring it is the user's")
}
