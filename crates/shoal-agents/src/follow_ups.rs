use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_store::operations::OperationId;

use crate::Agents;
use crate::restarts::answers::Answer;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::{alerts::AlertKind, space_names::SpaceName};

#[derive(Debug, PartialEq)]
pub(crate) enum Call {
    PassOn(shoal_protocol::approvals::Released),
    ReleaseEnded(SpaceId),
    ReleaseStopped(SpaceId, SpaceName),
    EndViewer(ExecutionId),
    CloseDemo(String),
    WakeRunner(ExecutionId),
    RecordExit(SpaceId),
    RecordMemory(ExecutionId, shoal_protocol::protocol::ScopeMemory),
    Checkpoint(SpaceId),
    Touch(SpaceId),
    Approval(Box<shoal_protocol::approvals::ApprovalRequest>),
    AboutSpace(SpaceName, SpaceId, AlertKind, String),
    EndTurn(
        shoal_protocol::space_names::SpaceSelector,
        Option<ExecutionId>,
        Option<String>,
    ),
    TurnUsage(
        shoal_protocol::space_names::SpaceSelector,
        Option<ExecutionId>,
        crate::time::UnixTime,
    ),
    Attest(Box<shoal_daemon_base::attestations::Attestable>),
    Merge(crate::execution_connection::RecordChange),
    StartWarnings(Box<crate::model::Space>, Vec<String>),
    Refresh(Box<crate::model::Workspace>),
    Settle(SpaceId),
    Reopened(shoal_daemon_base::foreign_follow_ups::ForeignFollowUps),
    WakeJobs,
    StillBlocked(SpaceId, crate::queue::wake::StillBlocked),
    Notify(Option<SpaceName>, AlertKind, String),
    NotifySpace(SpaceName, SpaceId, AlertKind, String),
}

#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    calls: Vec<Call>,
    coalesced_at: Option<usize>,
    wakes: Wakes,
    wakes_queue: bool,
    answers: Vec<(OperationId, Answer)>,
    user_alerted: bool,
}

impl FollowUps {
    pub(crate) fn call(call: Call) -> Self {
        Self {
            calls: vec![call],
            ..Self::default()
        }
    }

    pub(crate) fn close_demo(demo: Option<String>) -> Self {
        demo.map(|id| Self::call(Call::CloseDemo(id)))
            .unwrap_or_default()
    }

    pub(crate) fn settle(space: &SpaceId) -> Self {
        Self::call(Call::Settle(space.clone()))
    }

    pub(crate) fn notify(name: Option<&SpaceName>, kind: AlertKind, message: String) -> Self {
        Self::call(Call::Notify(name.cloned(), kind, message))
    }

    pub(crate) fn notify_space(
        name: &SpaceName,
        space: &SpaceId,
        kind: AlertKind,
        message: String,
    ) -> Self {
        Self::call(Call::NotifySpace(
            name.clone(),
            space.clone(),
            kind,
            message,
        ))
    }

    pub fn wake(wake: Wake) -> Self {
        Self {
            coalesced_at: Some(0),
            wakes: wake.into(),
            ..Self::default()
        }
    }

    pub fn alerted(alerted: shoal_daemon_base::notifications::Alerted) -> Self {
        if alerted == Default::default() {
            return Self::default();
        }
        Self {
            coalesced_at: Some(0),
            wakes: alerted.wakes,
            user_alerted: alerted.user,
            ..Self::default()
        }
    }

    pub fn wake_queue() -> Self {
        Self {
            coalesced_at: Some(0),
            wakes_queue: true,
            ..Self::default()
        }
    }

    pub fn answer(generation: OperationId, answer: Answer) -> Self {
        Self {
            coalesced_at: Some(0),
            answers: vec![(generation, answer)],
            ..Self::default()
        }
    }

    pub fn wake_if(changed: bool, wake: Wake) -> Self {
        match changed {
            true => Self::wake(wake),
            false => Self::default(),
        }
    }

    pub fn and(self, later: Self) -> Self {
        let coalesced_at = self
            .coalesced_at
            .or_else(|| later.coalesced_at.map(|index| self.calls.len() + index));
        let mut calls = self.calls;
        calls.extend(later.calls);
        let mut answers = self.answers;
        answers.extend(later.answers);
        Self {
            wakes: self.wakes | later.wakes,
            wakes_queue: self.wakes_queue || later.wakes_queue,
            user_alerted: self.user_alerted || later.user_alerted,
            answers,
            calls,
            coalesced_at,
        }
    }
}

impl Agents {
    pub async fn follow_up(&self, daemon: &dyn crate::daemon::Daemon, follow_ups: FollowUps) {
        let mut calls = follow_ups.calls.into_iter();
        for call in calls
            .by_ref()
            .take(follow_ups.coalesced_at.unwrap_or_default())
        {
            self.dispatch_call(daemon, call).await;
        }
        self.signals.wake(follow_ups.wakes);
        if follow_ups.user_alerted {
            self.notifications.recorded();
        }
        if follow_ups.wakes_queue {
            self.agent_queue.wake();
        }
        for (generation, answer) in &follow_ups.answers {
            self.restarts.answers.answer(*generation, answer);
        }
        for call in calls {
            self.dispatch_call(daemon, call).await;
        }
    }

    async fn dispatch_call(&self, daemon: &dyn crate::daemon::Daemon, call: Call) {
        match call {
            Call::Checkpoint(space) => daemon.checkpoints().checkpoint_after_agent(&space).await,
            Call::Touch(space) => daemon.spaces().touch(&space).await,
            Call::Approval(request) => daemon.approvals().notify_approval(&request).await,
            Call::AboutSpace(name, id, kind, message) => {
                let about = shoal_daemon_base::alerts::About::space(&name, &id);
                daemon.alerts().notify_about(about, kind, message).await;
            }
            Call::EndTurn(selector, execution, message) => {
                daemon
                    .turns()
                    .end_marked_turn(&selector, execution.as_ref(), message)
                    .await
            }
            Call::TurnUsage(selector, execution, ended) => {
                match daemon.spaces().space(&selector).await {
                    Ok(space) => daemon
                        .usage()
                        .record_turn(&space.id, execution.as_ref(), ended),
                    Err(error) => {
                        crate::log!("usage of the turn in {selector} not recorded: {error:#}")
                    }
                }
            }
            Call::Attest(attestable) => daemon.attestations().attest(*attestable).await,
            Call::Merge(change) => daemon.merges().update_merge_records(&change).await,
            Call::StartWarnings(space, warnings) => {
                daemon
                    .openings()
                    .tell_start_warnings(&space, &warnings)
                    .await
            }
            Call::Refresh(workspace) => daemon.openings().refresh_admitted(&workspace).await,
            Call::PassOn(released) => daemon.approvals().pass_on_released(&released).await,
            Call::ReleaseEnded(space) => {
                if let Err(error) = daemon.leases().release_ended_leases_of(&space).await {
                    crate::log!("leases of the agent of {space} not released: {error:#}");
                }
            }
            Call::ReleaseStopped(space, name) => {
                if let Err(error) = daemon.leases().release_ended_leases_of(&space).await {
                    crate::log!("leases of the agents stopped in {name} not released: {error:#}");
                }
            }
            Call::EndViewer(id) => daemon.viewers().end_viewer(&id),
            Call::CloseDemo(id) => Box::pin(self.close_demo_session(daemon, Some(id))).await,
            Call::WakeRunner(id) => daemon.job_stops().wake_runner_for_ended_job(&id).await,
            Call::RecordExit(space) => daemon.usage().record_exit(&space),
            Call::RecordMemory(id, memory) => {
                daemon.memory().record_scope_memory(&id, memory).await
            }
            Call::Reopened(follow_ups) => daemon.completions().follow_up_reopen(follow_ups).await,
            Call::StillBlocked(space, why) => daemon.alerts().tell_still_blocked(&space, why).await,
            Call::WakeJobs => daemon.job_admission().wake_jobs(),
            Call::Notify(name, kind, message) => {
                daemon.alerts().notify(name.as_ref(), kind, message).await
            }
            Call::NotifySpace(name, space, kind, message) => {
                daemon
                    .alerts()
                    .notify_space(&name, &space, kind, message)
                    .await
            }
            Call::Settle(space) => daemon.links().settle_agent(&space),
        }
    }
}

#[cfg(test)]
mod tests;
