//! Gives a space access to a worktree wherever its home is: on another
//! machine, to this machine's replica of it.
use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
use shoal_daemon_base::callers::reach::{Question, worktrees::Decision};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::hub::Member;
use shoal_protocol::model::{
    AskedAccess, AskedReplica, EnteredWorktree, GivenAccess, WorktreeHold, WorktreeSelector,
};
use shoal_protocol::protocol::{Operation, SpaceMethod};
use shoal_store::State;
use shoal_store::workspace_records::StoredCheckout;

use super::locating::{Elsewhere, Whereabouts};
use super::making::Taken;
use crate::accesses::records as accesses;
use crate::scope::{Caller, Requester};
use crate::state::WorkspaceState;
use crate::{Spaces, daemon::Daemon, model::Access};

impl Spaces {
    /// [`Self::share_worktree`], once the directory of the worktree is here.
    pub async fn give_worktree_access(
        &self,
        daemon: &Arc<dyn Daemon>,
        space: &SpaceId,
        selector: &WorktreeSelector,
        given: (Access, Option<WorktreeHold>),
        caller: &Caller,
    ) -> Result<GivenAccess> {
        let given = self.share_worktree(daemon, space, selector, given, caller);
        let given = given.await?;
        self.await_made(&given.worktree.id).await?;
        Ok(given)
    }

    /// Gives `space`, which the caller controls, `access` to the worktree
    /// `selector` names. The caller may give access to a worktree whose home
    /// is here, while the home decides for one elsewhere, unless the caller
    /// has that access to this machine's replica already.
    pub(crate) async fn share_worktree(
        &self,
        daemon: &Arc<dyn Daemon>,
        space: &SpaceId,
        selector: &WorktreeSelector,
        (access, hold): (Access, Option<WorktreeHold>),
        caller: &Caller,
    ) -> Result<GivenAccess> {
        let found = self.locate_worktree(&**daemon, selector).await?;
        let worktree = found.worktree().clone();
        if let Whereabouts::Elsewhere(elsewhere) = &found {
            let question = needed(access, hold.is_some());
            let reached = self.reaches_replica(&**daemon, caller, elsewhere, question);
            if !reached.await? {
                let access = AskedAccess::Exactly {
                    access,
                    hold: hold.is_some(),
                };
                let asking = (access, hold.clone());
                self.access_from_home(daemon, space, elsewhere, asking, caller)
                    .await?;
            }
        }
        (self.set_worktree_access(&**daemon, space, &worktree, access, hold)).await
    }

    /// The worktree `selector` names, with a space that has access to it,
    /// once its directory is here. A caller that does not read a replica of
    /// it here gets the widest access the home gives, and the replica is
    /// made if this machine has none.
    pub async fn enter_worktree(
        &self,
        daemon: &Arc<dyn Daemon>,
        caller: &Caller,
        selector: &WorktreeSelector,
    ) -> Result<EnteredWorktree> {
        let found = self.locate_worktree(&**daemon, selector).await?;
        let worktree = found.worktree().clone();
        match &found {
            Whereabouts::Here(_) => {
                (self.check_home_access(&**daemon, caller, selector, Access::Read)).await?;
            }
            Whereabouts::Elsewhere(elsewhere) => {
                let reached = self.reaches_replica(&**daemon, caller, elsewhere, Question::Read);
                if !reached.await? {
                    let (space, asking) = (&caller.space_id, (AskedAccess::Widest, None));
                    let taken = self.access_from_home(daemon, space, elsewhere, asking, caller);
                    let taken = taken.await?;
                    self.set_worktree_access(&**daemon, space, &worktree, taken.access, None)
                        .await?;
                }
                self.await_made(&worktree).await?;
            }
        }
        let state = self.store.state();
        Ok(EnteredWorktree {
            space: accesses::acting_in(&state, &worktree, Some(&caller.space_id))
                .with_context(|| format!("no space has access to worktree {worktree}"))?,
            worktree: (accesses::worktrees(&state, std::slice::from_ref(&worktree)).pop())
                .context("the worktree went meanwhile")?,
        })
    }

    /// Refuses unless the caller may start a space with `access` to the
    /// worktree `selector` names. The home decides for one elsewhere.
    pub async fn check_home_access(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &WorktreeSelector,
        access: Access,
    ) -> Result<()> {
        let Whereabouts::Here(here) = self.locate_worktree(daemon, selector).await? else {
            return Ok(());
        };
        let question = needed(access, access == Access::Write);
        let message = format!("{} is outside this space's scope", here.label());
        let coordination = daemon.coordination();
        let daemon = daemon.coordination_daemon();
        (coordination.ensure_worktree(daemon, caller, &here.id, question, message)).await
    }

    /// [`Self::check_home_access`] of a worktree elsewhere, which its home
    /// `home` answers unless the caller reaches this machine's replica. The
    /// refusal of a scoped caller names no machine.
    pub(crate) async fn ensure_home_gives(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        (elsewhere, home): (&Elsewhere, &Member),
        access: Access,
    ) -> Result<()> {
        let question = needed(access, access == Access::Write);
        if self
            .reaches_replica(daemon, caller, elsewhere, question)
            .await?
        {
            return Ok(());
        }
        ensure!(
            home.connected,
            "the home machine of worktree {} is not connected, so it cannot check your access to it",
            elsewhere.worktree
        );
        let worktree = WorktreeSelector::Id(elsewhere.worktree.clone());
        let asking = Operation::Space(SpaceMethod::CheckWorktreeAccess { worktree, access });
        (daemon.relay().ask_machine(home, asking, caller))
            .await
            .map(drop)
    }

    /// [`Self::ensure_home_gives`], which a caller that controls every space
    /// skips while the home is offline and cannot answer.
    pub(crate) async fn check_home_gives(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        (elsewhere, home): (&Elsewhere, &Member),
        access: Access,
    ) -> Result<()> {
        if caller.controls_every_space() && !home.connected {
            return Ok(());
        }
        (self.ensure_home_gives(daemon, caller, (elsewhere, home), access)).await
    }

    /// Whether the caller has the access `question` asks of this machine's
    /// replica, which it then passes on without the home.
    pub(crate) async fn reaches_replica(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        elsewhere: &Elsewhere,
        question: Question,
    ) -> Result<bool> {
        if elsewhere.replica.is_none() {
            return Ok(false);
        }
        let coordination = daemon.coordination();
        let daemon = daemon.coordination_daemon();
        let decision =
            coordination.worktree_decision(daemon, caller, &elsewhere.worktree, question);
        Ok(decision.await? == Decision::Yes)
    }

    /// The access the home lets the caller give `space` to the replica, which
    /// is made for it if this machine has none.
    async fn access_from_home(
        &self,
        daemon: &Arc<dyn Daemon>,
        space: &SpaceId,
        elsewhere: &Elsewhere,
        (access, hold): (AskedAccess, Option<WorktreeHold>),
        caller: &Caller,
    ) -> Result<Taken> {
        let home = super::home::joined_machine(&**daemon, &elsewhere.home).await?;
        let asked = AskedReplica::OfWorktree {
            worktree: elsewhere.worktree.clone(),
            access,
        };
        (self.take_replica(daemon, space, &home, (asked, hold), caller)).await
    }

    /// Waits until the directory of a replica this machine makes exists.
    async fn await_made(&self, worktree: &WorktreeId) -> Result<()> {
        let mut changed = shoal_store::lifecycle::watch_worktree(&self.store, worktree);
        while !made(&self.store.state(), worktree)? {
            changed.changed().await;
        }
        Ok(())
    }
}

/// What the caller needs of a worktree to give a space `access` to it.
pub(super) fn needed(access: Access, hold: bool) -> Question {
    match (access, hold) {
        (Access::Read, false) => Question::Read,
        (Access::Read, true) | (Access::Write, _) => Question::Control,
    }
}

fn made(state: &State, worktree: &WorktreeId) -> Result<bool> {
    let row = shoal_store::spaces::worktree_row(state, worktree)
        .context("the worktree went before it was made")?;
    match (&row.checkout, row.state) {
        (StoredCheckout::Created { .. }, _) => Ok(true),
        (StoredCheckout::Pending { .. }, WorkspaceState::Failed) => bail!(
            "{} was not made: {}",
            accesses::label(state, worktree),
            row.record.error.as_deref().unwrap_or("its creation failed")
        ),
        (StoredCheckout::Pending { .. }, _) => Ok(false),
    }
}

#[cfg(test)]
mod tests;
