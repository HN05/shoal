//! What follows a committed change of the spaces' records, as values the
//! change's writer returns and [`Spaces::follow_up`] runs after the commit.
//! See `docs/design/daemon.md#transactions`.
use std::collections::VecDeque;

use anyhow::{Context, Result};
use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

use crate::{
    Spaces, approvals::Released, daemon::Daemon, notifications::AlertKind,
    opened_elsewhere::Followed,
};

/// The follow-ups of one or more changes, run in the order they were added,
/// then the wakes. A call added twice runs once.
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
    /// Run what a change of coordination's records, such as closing
    /// threads, causes.
    Coordination(shoal_coordination::follow_ups::FollowUps),
    TellOtherMachines(SpaceId, Followed),
    /// Publish the space's progress to its draft PRs.
    PublishProgress(SpaceId),
    /// Wake the writer of the blocker sections a change queued.
    WriteSections,
    /// Write the dependencies the space's blockers wait for.
    WriteDependencies(SpaceId),
    /// Remove the queued dependencies from the forge.
    RemoveDependencies,
    SettleAgents(SpaceId),
    ForgetLastSessions(SpaceId),
    CancelStoppedRestores(SpaceId, EndCause),
    Notify(Notice),
    /// Pass the requests that a decider that ended released on to their
    /// new deciders.
    PassOnReleased(Released),
    /// Wake the follows of the user's alerts, which a change recorded.
    UserAlertsRecorded,
    /// Tell the space's agent on its next turn.
    TellAgent(SpaceId, AlertKind, String),
    /// Pass the pending requests of the space, which moved to another
    /// place in the tree, and of those below it, up the tree they are in.
    PassOnMoved(SpaceId),
    /// Tell the coordinators a space left and gained, but for the party
    /// of the space that moved it.
    TellCoordinatorsOfMove(Box<crate::model::Reparented>, SpaceId),
}

/// An alert about a space to its coordinator, or else the user.
#[derive(Debug, PartialEq)]
pub struct Notice {
    pub name: SpaceName,
    pub id: SpaceId,
    pub kind: AlertKind,
    pub message: String,
}

impl Notice {
    pub fn about(name: &SpaceName, id: &SpaceId, kind: AlertKind, message: String) -> Self {
        Self {
            name: name.clone(),
            id: id.clone(),
            kind,
            message,
        }
    }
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
        if !self.calls.contains(&call) {
            self.calls.push(call);
        }
        self
    }

    /// `self`'s calls, then `later`'s.
    pub fn and(self, later: Self) -> Self {
        let Self { wakes, calls } = later;
        let joined = Self {
            wakes: self.wakes | wakes,
            ..self
        };
        calls.into_iter().fold(joined, Self::then)
    }

    #[cfg(test)]
    pub(crate) fn calls(&self) -> &[FollowUp] {
        &self.calls
    }
}

impl Spaces {
    /// Runs `follow_ups` after the commit of the change that returned them,
    /// then those that the changes the calls make cause in turn. A failed
    /// call is logged, and the change it follows stands. The first failure
    /// of a call whose caller reports it, a demo stop, is returned once
    /// every call has run.
    pub async fn follow_up(&self, daemon: &dyn Daemon, follow_ups: FollowUps) -> Result<()> {
        let FollowUps { mut wakes, calls } = follow_ups;
        let mut calls = VecDeque::from(calls);
        let mut failed = Ok(());
        while let Some(call) = calls.pop_front() {
            match self.call(daemon, call).await {
                Ok(caused) => {
                    wakes = wakes | caused.wakes;
                    calls.extend(caused.calls);
                }
                Err(error) => failed = failed.and(Err(error)),
            }
        }
        self.signals.wake(wakes);
        failed
    }

    /// Sends `notice`, which follows an effect rather than a change of the
    /// spaces' records, such as a hook's failure.
    pub(crate) async fn notify(&self, daemon: &dyn Daemon, notice: Notice) {
        let notified = self.follow_up(daemon, FollowUps::call(FollowUp::Notify(notice)));
        if let Err(error) = notified.await {
            crate::log!("notice not sent: {error:#}");
        }
    }

    /// Returns what the changes the call made cause.
    async fn call(&self, daemon: &dyn Daemon, call: FollowUp) -> Result<FollowUps> {
        match call {
            FollowUp::StopDemos(id) => {
                let selector = SpaceSelector::id(&id);
                let stopped = daemon.demos().stop_demos(&selector, None).await;
                stopped.context("its demos did not stop; `shoal demo stop` stops them")?;
            }
            FollowUp::Coordination(follow_ups) => {
                let coordination = daemon.coordination();
                (coordination.follow_up(daemon.coordination_daemon(), follow_ups)).await;
            }
            FollowUp::TellOtherMachines(id, followed) => {
                self.tell_other_machines(daemon, &id, followed).await;
            }
            FollowUp::PublishProgress(id) => self.publications.request(&id),
            FollowUp::WriteSections => self.publications.request_sections(),
            // What the forge refused waits for the next blocker check.
            FollowUp::WriteDependencies(id) => {
                let (recorded, written) = self.write_dependencies(daemon, &id).await;
                if let Err(error) = written {
                    crate::log!("blocker dependencies of {id} unwritten: {error:#}");
                }
                return Ok(recorded);
            }
            FollowUp::RemoveDependencies => {
                if let Err(error) = self.remove_dependencies(daemon).await {
                    crate::log!("blocker dependencies unremoved: {error:#}");
                }
            }
            FollowUp::SettleAgents(id) => daemon.assignees().settle_agents(&id),
            FollowUp::ForgetLastSessions(id) => daemon.agents().forget_last_sessions(&id).await,
            FollowUp::CancelStoppedRestores(id, cause) => {
                if let Err(error) = daemon.queue().cancel_stopped_restores(&id, &cause).await {
                    crate::log!("agent queue: {error:#}");
                }
            }
            FollowUp::PassOnReleased(released) => {
                let coordination = daemon.coordination();
                (coordination.pass_on_released(daemon.coordination_daemon(), &released)).await;
            }
            FollowUp::UserAlertsRecorded => self.notifications.recorded(),
            FollowUp::TellAgent(id, kind, message) => {
                let told = daemon
                    .messages()
                    .queue_agent_message_next_turn(&id, kind, message);
                if let Err(error) = told.await {
                    crate::log!("{id}'s agent not told: {error:#}");
                }
            }
            FollowUp::PassOnMoved(id) => {
                let coordination = daemon.coordination();
                let passed = coordination.pass_on_moved(daemon.coordination_daemon(), &id);
                if let Err(error) = passed.await {
                    crate::log!("requests below {id} not passed on: {error:#}");
                }
            }
            FollowUp::TellCoordinatorsOfMove(reparented, by) => {
                (self.tell_coordinators_of_move(daemon, &reparented, &by)).await;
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
        Ok(FollowUps::default())
    }
}

#[cfg(test)]
mod tests;
