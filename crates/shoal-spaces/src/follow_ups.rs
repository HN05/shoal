//! What follows a committed change of the spaces' records, as values the
//! change's writer returns and [`Spaces::follow_up`] runs after the commit.
//! See `docs/design/daemon.md#transactions`.
use anyhow::{Context, Result};
use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

use crate::{
    Spaces, daemon::Daemon, notifications::AlertKind, opened_elsewhere::Followed,
    threads::ThreadsDelivered as Delivered,
};

/// The follow-ups of one or more changes, run in the order they were added,
/// then the wakes.
#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    wakes: Wakes,
    calls: Vec<FollowUp>,
}

/// A call into another subsystem, or into the spaces' own memory, that a
/// change causes.
#[derive(Debug, PartialEq)]
pub enum FollowUp {
    StopDemos(SpaceId),
    /// Announce what a change of threads delivered.
    Announce(Delivered),
    TellOtherMachines(SpaceId, Followed),
    /// Publish the space's progress to its draft PRs.
    PublishProgress(SpaceId),
    /// Write the blocker sections queued in the store.
    PublishSections,
    /// Write the dependencies the space's blockers wait for.
    WriteDependencies(SpaceId),
    /// Remove the queued dependencies from the forge.
    RemoveDependencies,
    SettleAgents(SpaceId),
    ForgetLastSessions(SpaceId),
    CancelStoppedRestores(SpaceId),
    Notify(Notice),
}

/// An alert about a space to its coordinator, or else the user.
#[derive(Debug, PartialEq)]
pub struct Notice {
    pub name: SpaceName,
    pub id: SpaceId,
    pub kind: AlertKind,
    pub message: String,
}

impl FollowUps {
    pub fn wake(wake: Wake) -> Self {
        Self {
            wakes: wake.into(),
            calls: Vec::new(),
        }
    }

    pub fn call(call: FollowUp) -> Self {
        Self::default().then(call)
    }

    pub fn then(mut self, call: FollowUp) -> Self {
        self.calls.push(call);
        self
    }

    /// In the order they run.
    pub fn calls(&self) -> &[FollowUp] {
        &self.calls
    }

    /// `self`'s calls, then `later`'s.
    pub fn and(mut self, later: Self) -> Self {
        self.wakes = self.wakes | later.wakes;
        self.calls.extend(later.calls);
        self
    }
}

impl Spaces {
    /// Runs `follow_ups` after the commit of the change that returned them.
    /// A failed call is logged, and the change it follows stands. The
    /// first failure of a call whose caller reports it, a demo stop, is
    /// returned once every call has run.
    pub async fn follow_up(&self, daemon: &dyn Daemon, follow_ups: FollowUps) -> Result<()> {
        let mut failed = Ok(());
        for call in follow_ups.calls {
            let called = self.call(daemon, call).await;
            failed = failed.and(called);
        }
        self.signals.wake(follow_ups.wakes);
        failed
    }

    async fn call(&self, daemon: &dyn Daemon, call: FollowUp) -> Result<()> {
        match call {
            FollowUp::StopDemos(id) => {
                let selector = SpaceSelector::id(&id);
                let stopped = daemon.demos().stop_demos(&selector, None).await;
                return stopped.context("its demos did not stop; `shoal demo stop` stops them");
            }
            FollowUp::Announce(delivered) => {
                let coordination = daemon.coordination();
                (coordination.announce_threads(daemon.coordination_daemon(), delivered)).await;
            }
            FollowUp::TellOtherMachines(id, followed) => {
                self.tell_other_machines(daemon, &id, followed).await;
            }
            FollowUp::PublishProgress(id) => self.publications.request(&id),
            FollowUp::PublishSections => self.publications.request_sections(),
            // What the forge refused waits for the next blocker check.
            FollowUp::WriteDependencies(id) => {
                if let Err(error) = self.write_dependencies(daemon, &id).await {
                    crate::log!("blocker dependencies of {id} unwritten: {error:#}");
                }
            }
            FollowUp::RemoveDependencies => {
                if let Err(error) = self.remove_dependencies(daemon).await {
                    crate::log!("blocker dependencies unremoved: {error:#}");
                }
            }
            FollowUp::SettleAgents(id) => daemon.assignees().settle_agents(&id),
            FollowUp::ForgetLastSessions(id) => daemon.agents().forget_last_sessions(&id).await,
            FollowUp::CancelStoppedRestores(id) => {
                if let Err(error) = daemon.queue().cancel_stopped_restores(&id).await {
                    crate::log!("agent queue: {error:#}");
                }
            }
            FollowUp::Notify(notice) => {
                (daemon.coordination().notify_space(
                    daemon.coordination_daemon(),
                    &notice.name,
                    &notice.id,
                    notice.kind,
                    notice.message,
                ))
                .await;
            }
        }
        Ok(())
    }
}
