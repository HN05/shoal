//! What follows a committed change of the agents' records, as values the
//! change's writer returns and [`Agents::follow_up`] runs after the commit.
//! See `docs/design/daemon.md#transactions`.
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
    Reopen(SpaceId),
    WakeJobs,
    StillBlocked(SpaceId, crate::queue::wake::StillBlocked),
    Notify(Option<SpaceName>, AlertKind, String),
    NotifySpace(SpaceName, SpaceId, AlertKind, String),
    LaunchFailed(SpaceId, String),
}

/// The follow-ups of one or more changes.
#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    calls: Vec<Call>,
    /// Coalesce local wakes and answers at the first local change.
    local_at: Option<usize>,
    wakes: Wakes,
    /// Wake the agent queue's dispatcher: a slot may have freed or a
    /// launch may go.
    queue: bool,
    /// Answer the requests for each restart, by its generation.
    answers: Vec<(OperationId, Answer)>,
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
            local_at: Some(0),
            wakes: wake.into(),
            ..Self::default()
        }
    }

    pub fn wake_queue() -> Self {
        Self {
            local_at: Some(0),
            queue: true,
            ..Self::default()
        }
    }

    /// Answer the requests for the restart of `generation`.
    pub fn answer(generation: OperationId, answer: Answer) -> Self {
        Self {
            local_at: Some(0),
            answers: vec![(generation, answer)],
            ..Self::default()
        }
    }

    /// `wake` when `changed`, else none.
    pub fn wake_if(changed: bool, wake: Wake) -> Self {
        match changed {
            true => Self::wake(wake),
            false => Self::default(),
        }
    }

    /// `self`'s follow-ups and `later`'s.
    pub fn and(self, later: Self) -> Self {
        let local_at = self
            .local_at
            .or_else(|| later.local_at.map(|index| self.calls.len() + index));
        let mut calls = self.calls;
        calls.extend(later.calls);
        let mut answers = self.answers;
        answers.extend(later.answers);
        Self {
            wakes: self.wakes | later.wakes,
            queue: self.queue || later.queue,
            answers,
            calls,
            local_at,
        }
    }
}

impl Agents {
    async fn report_launch_failure(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        error: &str,
    ) {
        use shoal_protocol::space_names::SpaceSelector;
        use shoal_selectors::Selector;
        let Ok(space) = daemon.spaces().space(&SpaceSelector::id(space)).await else {
            return;
        };
        let (name, number) = (&space.name, space.number);
        let message = format!(
            "{name} did not start: {error}; `shoal resume {number}` starts its agent again, and `shoal rm {number}` removes the space",
            number = Selector::from(number)
        );
        (daemon
            .alerts()
            .notify_space(name, &space.id, AlertKind::StartFailed, message))
        .await;
    }

    /// Runs `follow_ups` after the commit of the change that returned them.
    pub async fn follow_up(&self, daemon: &dyn crate::daemon::Daemon, follow_ups: FollowUps) {
        let mut calls = follow_ups.calls.into_iter();
        for call in calls.by_ref().take(follow_ups.local_at.unwrap_or_default()) {
            self.dispatch_call(daemon, call).await;
        }
        self.signals.wake(follow_ups.wakes);
        if follow_ups.queue {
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
            Call::Merge(change) => {
                daemon.merges().update_merge_records(&change).await;
                daemon.merges().follow_pushed_merge_runs(&change).await;
            }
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
            Call::Reopen(space) => daemon.completions().reopen_for_resume(&space).await,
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
            Call::LaunchFailed(space, error) => {
                self.report_launch_failure(daemon, &space, &error).await
            }
            Call::Settle(space) => daemon.links().settle_agent(&space),
        }
    }
}

#[cfg(test)]
mod tests;
