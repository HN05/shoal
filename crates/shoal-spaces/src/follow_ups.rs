use std::collections::VecDeque;

use anyhow::{Context, Result};
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

use crate::{
    Spaces, approvals::Released, daemon::Daemon, notifications::AlertKind,
    opened_elsewhere::Followed,
};

#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    wakes: Wakes,
    calls: Vec<FollowUp>,
}

#[derive(Debug, PartialEq)]
pub enum FollowUp {
    StopDemos(SpaceId),
    Coordination(shoal_coordination::follow_ups::FollowUps),
    TellOtherMachines(SpaceId, Followed),
    PublishProgress(SpaceId),
    WriteSections,
    SettleAgents(SpaceId),
    ForgetLastSessions(SpaceId),
    CancelStoppedRestores(SpaceId, EndCause),
    EndHandedRuns(SpaceId),
    Notify(Notice),
    PassOnReleased(Released),
    UserAlertsRecorded,
    /// Tells the space's agent, waking it as the kind does by default.
    TellAgent(SpaceId, AlertKind, String),
    WakeAgent(SpaceId, AlertKind, String),
    PassOnMoved(SpaceId),
    TellCoordinatorsOfMove(Box<crate::model::Reparented>, SpaceId),
}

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
    /// A failed call is logged, and the change it follows stands. The first
    /// failure of a call whose caller reports it, a demo stop, is returned once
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

    pub(crate) async fn notify(&self, daemon: &dyn Daemon, notice: Notice) {
        let notified = self.follow_up(daemon, FollowUps::call(FollowUp::Notify(notice)));
        if let Err(error) = notified.await {
            crate::log!("notice not sent: {error:#}");
        }
    }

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
            FollowUp::SettleAgents(id) => daemon.assignees().settle_agents(&id),
            FollowUp::ForgetLastSessions(id) => daemon.agents().forget_last_sessions(&id).await,
            FollowUp::CancelStoppedRestores(id, cause) => {
                if let Err(error) = daemon.queue().cancel_stopped_restores(&id, &cause).await {
                    crate::log!("agent queue: {error:#}");
                }
            }
            FollowUp::EndHandedRuns(id) => daemon.queue().end_handed_runs(&id),
            FollowUp::PassOnReleased(released) => {
                let coordination = daemon.coordination();
                (coordination.pass_on_released(daemon.coordination_daemon(), &released)).await;
            }
            FollowUp::UserAlertsRecorded => self.notifications.recorded(),
            FollowUp::TellAgent(id, kind, message) => {
                let told = daemon.messages().queue_agent_message(&id, kind, message);
                if let Err(error) = told.await {
                    crate::log!("{id}'s agent not told: {error:#}");
                }
            }
            FollowUp::WakeAgent(id, kind, message) => {
                let alert = NewAlert::shoal(kind, About::default(), message).waking(true);
                let told = daemon.messages().queue_alert(&id, alert, false);
                if let Err(error) = told.await {
                    crate::log!("{id}'s agent not told: {error:#}");
                }
            }
            FollowUp::PassOnMoved(id) => self.pass_on_moved(daemon, &id).await,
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
