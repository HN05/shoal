//! A copy opens below the space its original is below, so only a copy of a
//! space below the caller's own skips the `admin` permission: one of its own
//! would open beside it, where a scoped caller creates nothing.
use crate::Spaces;
use crate::daemon::Daemon;
use shoal_daemon_base::callers::reach::Question;
use std::path::Path;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    model::Space,
    scope::Caller,
    transfer::{MoveDestination, MoveOrder},
};

pub fn moves_without_permission(caller: &Caller, order: &MoveOrder) -> bool {
    matches!(order.destination, MoveDestination::Machine(_))
        && !(order.keep && order.spaces.contains(&caller.space_id))
}

impl Spaces {
    pub async fn authorize_joined_move(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        spaces: &[SpaceId],
    ) -> Result<()> {
        for space in self.reached_move_spaces(daemon, caller, spaces).await? {
            let selector = SpaceSelector::id(&space.id);
            daemon
                .coordination()
                .authorize_held_removal(daemon.coordination_daemon(), caller, &selector, false)
                .await?;
        }
        Ok(())
    }

    /// Refuses together those outside `caller`'s scope, so that its command
    /// asks to reach them all at once. One with neither a space nor a record
    /// here is refused as absent, which sends the request to the machine that
    /// runs it.
    pub(crate) async fn reached_move_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        ids: &[SpaceId],
    ) -> Result<Vec<Space>> {
        let (mut spaces, mut checks) = (Vec::new(), Vec::new());
        for id in ids {
            let selector = SpaceSelector::id(id);
            match self.space(&selector).await {
                Ok(space) => {
                    let coordination = daemon.coordination();
                    let at = daemon.coordination_daemon();
                    checks.push(
                        coordination
                            .ensure_reaches(at, caller, &space, Question::Control)
                            .await,
                    );
                    spaces.push(space);
                }
                Err(absent) => {
                    let Ok(removed) = self.restorable_space(daemon, &selector).await else {
                        return Err(absent);
                    };
                    checks.push(self.ensure_may_restore(daemon, &removed, caller).await);
                }
            }
        }
        OutsideReach::together(checks)?;
        Ok(spaces)
    }

    pub async fn copies_for_joined_machine(
        &self,
        caller: &Caller,
        selector: &SpaceSelector,
        file: &Path,
    ) -> Result<bool> {
        let space = self.space(selector).await?;
        let staged = (self.paths.move_packages()).join(crate::transfer::package_name(&space.id));
        Ok(file == staged && space.id != caller.space_id)
    }

    /// The request's scope check makes the copied space one below.
    pub async fn copies_other_than_own(
        &self,
        caller: &Caller,
        selector: &SpaceSelector,
    ) -> Result<bool> {
        Ok(self.select_space_id(selector).await? != caller.space_id)
    }

    pub async fn moves_to_joined_machine(&self, selector: &SpaceSelector) -> Result<bool> {
        let Ok(space) = self.space(selector).await else {
            return Ok(false);
        };
        let record = self.move_record(&space.id).await?;
        Ok(record.is_some_and(|record| matches!(record.destination, MoveDestination::Machine(_))))
    }
}

#[cfg(test)]
mod tests;
