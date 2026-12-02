//! What follows a committed change of the links' records, as values the
//! change's writer returns and [`Links::follow_up`] runs after the commit.
//! See `docs/design/daemon.md#transactions`.
use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};

use crate::{Links, daemon::Daemon, wait::conflict_cancels::Conflict};

/// The follow-ups of one or more changes, run in the order they were added,
/// then the wakes.
#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    wakes: Wakes,
    calls: Vec<FollowUp>,
}

/// A call into another subsystem, or into the links' own memory, that a
/// change causes.
#[derive(Debug, PartialEq)]
pub enum FollowUp {
    /// Sync the repository's default branch, which a merge moved and other
    /// workspaces' conflict checks read.
    SyncRepository(RepositoryId),
    /// Publish the space's progress to its PRs, whose draft state it
    /// follows.
    PublishProgress(SpaceId),
    /// Settle the agent account on the space's issues again.
    SettleAgents(SpaceId),
    /// Cancel the CI at the heads of the space's PRs that newly conflict.
    CancelConflictingRuns(SpaceId, Vec<Conflict>),
}

impl FollowUps {
    pub fn wake(wake: Wake) -> Self {
        Self {
            wakes: wake.into(),
            calls: Vec::new(),
        }
    }

    /// [`Self::wake`] when `woken`, else nothing.
    pub fn wake_if(woken: bool, wake: Wake) -> Self {
        match woken {
            true => Self::wake(wake),
            false => Self::default(),
        }
    }

    pub fn call(call: FollowUp) -> Self {
        Self::default().then(call)
    }

    pub fn then(mut self, call: FollowUp) -> Self {
        self.calls.push(call);
        self
    }

    /// `self`'s calls, then `later`'s.
    pub fn and(mut self, later: Self) -> Self {
        self.wakes = self.wakes | later.wakes;
        self.calls.extend(later.calls);
        self
    }
}

impl Links {
    /// Runs `follow_ups` after the commit of the change that returned them.
    /// A failed call is logged, and the change it follows stands.
    pub async fn follow_up(&self, daemon: &dyn Daemon, follow_ups: FollowUps) {
        for call in follow_ups.calls {
            self.call(daemon, call).await;
        }
        self.signals.wake(follow_ups.wakes);
    }

    async fn call(&self, daemon: &dyn Daemon, call: FollowUp) {
        match call {
            FollowUp::SyncRepository(id) => daemon.repositories().request_sync(&id),
            FollowUp::PublishProgress(id) => daemon.progress().request_publication(&id),
            FollowUp::SettleAgents(id) => self.agent_settles().request(&id),
            FollowUp::CancelConflictingRuns(id, conflicts) => {
                self.cancel_conflicting_runs(daemon, &id, conflicts).await;
            }
        }
    }
}
