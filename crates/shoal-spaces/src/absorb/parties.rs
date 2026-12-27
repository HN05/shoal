use crate::Spaces;
use crate::daemon::Daemon;
use crate::scope::Requester;
use anyhow::{Context as _, Result, ensure};

use super::{records::TakenOver, transfer::Transferred};
use crate::{model::Space, protocol::QueuedLaunches, scope::Caller};
use shoal_protocol::{
    absorb::{Absorb, Absorbed},
    space_names::SpaceSelector,
};

pub(super) struct Parties {
    pub(super) target: Space,
    pub(super) into: Space,
    pub(super) forced: bool,
    pub(super) release_holds: bool,
}

impl Parties {
    pub(super) fn absorbed(&self, transferred: Transferred, taken: TakenOver) -> Absorbed {
        Absorbed {
            space: self.target.space_ref(),
            into: self.into.space_ref(),
            worktrees: transferred.worktrees,
            links: taken.links,
            files: taken.files,
            threads: taken.threads,
            children: transferred.children,
            withdrawn: taken.withdrawn,
            warnings: taken.warnings,
        }
    }
}

impl Spaces {
    /// The caller's scope already confined the target to below its own space
    /// and the space that takes it to one it reaches.
    pub(super) async fn absorb_parties(
        &self,
        daemon: &dyn Daemon,
        request: &Absorb,
        caller: &Caller,
    ) -> Result<Parties> {
        let target = self.space(&request.space).await?;
        let into = self
            .absorber(&target, request.into.as_ref(), caller)
            .await?;
        self.ensure_outside(&target, &into).await?;
        shoal_protocol::target_checks::LifecycleEvent::Receive
            .judge(&into)
            .require()?;
        ensure_children_here(daemon, &target).await?;
        let forced = self.ensure_done(&target, request.force).await?;
        if target.worktree().is_some() {
            self.check_lifecycle(&target.id).await?;
        }
        self.check_transfer(&target, &into.id, forced)?;
        let release_holds = self.absorb_holds(daemon, &target, caller).await?;
        Ok(Parties {
            target,
            into,
            forced,
            release_holds,
        })
    }

    pub(super) async fn stop_absorbed(&self, daemon: &dyn Daemon, parties: &Parties) -> Result<()> {
        let selector = SpaceSelector::id(&parties.target.id);
        (daemon
            .agents()
            .stop_space_manually(&selector, false, QueuedLaunches::Cancel))
        .await?;
        Ok(())
    }

    async fn absorber(
        &self,
        target: &Space,
        into: Option<&SpaceSelector>,
        caller: &Caller,
    ) -> Result<Space> {
        match (into, caller.space_id.clone().unless_root()) {
            (Some(into), _) => self.space(into).await,
            (None, Some(own)) => self.space(&SpaceSelector::id(&own)).await,
            (None, None) => {
                let parent = target
                    .parent
                    .as_ref()
                    .context("the space's parent is unavailable")?;
                ensure!(
                    !parent.id.is_root(),
                    "{} is a top-level space; name the space that takes its work with --into",
                    target.label()
                );
                self.space(&SpaceSelector::id(&parent.id)).await
            }
        }
    }

    async fn ensure_outside(&self, target: &Space, into: &Space) -> Result<()> {
        let inside = self.within_subtree(&target.id, &into.id).await?;
        ensure!(
            !inside,
            "{} is {} or below it, which absorbing it removes or moves; name another space with --into",
            into.label(),
            target.label()
        );
        Ok(())
    }

    async fn ensure_done(&self, target: &Space, force: bool) -> Result<bool> {
        if self.done_at_head(target).await? {
            return Ok(false);
        }
        shoal_protocol::target_checks::lifecycle::absorb_done(target, false, force)?;
        Ok(true)
    }

    async fn absorb_holds(
        &self,
        daemon: &dyn Daemon,
        target: &Space,
        caller: &Caller,
    ) -> Result<bool> {
        if caller.removes_over_holds() {
            return Ok(true);
        }
        if !self.user_holds(&target.id) {
            return Ok(false);
        }
        daemon
            .coordination()
            .authorize_taking_holds(daemon.coordination_daemon(), caller, target, true)
            .await?;
        Ok(true)
    }
}

/// The transfer moves the children up in this machine's store alone, and the
/// removal refuses to take one that stayed below.
async fn ensure_children_here(daemon: &dyn Daemon, target: &Space) -> Result<()> {
    let elsewhere = daemon.hub().children_elsewhere(&target.id).await?;
    let names: Vec<&str> = (elsewhere.iter())
        .map(|child| child.name.as_str())
        .collect();
    ensure!(
        names.is_empty(),
        "{} has children on other machines, which absorb cannot move up: {}; move them below another space with shoal reparent first",
        target.label(),
        names.join(", ")
    );
    Ok(())
}
