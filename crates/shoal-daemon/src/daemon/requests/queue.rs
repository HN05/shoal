//! The daemon's answers to [`QueueMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
mod handed_runs;
mod listing;

use shoal_daemon_base::callers::reach::Reading;
use std::sync::Arc;

use anyhow::{Result, ensure};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::Member;

use super::super::{
    Manager,
    answer::Answer,
    queued_starts,
    scope::{Caller, Need, Scoped, confine_target},
    target_checks::{Checked, TargetCheck},
};

use crate::protocol::{Body, ErrorCode, Operation, QueueMethod, RemoteError};
use crate::refusal::{Reason, Refusal};
use crate::state::QueueKind;
use shoal_agents::queue::commands::{CommandRequest, admit_command};
use shoal_protocol::handed_runs::Handing;
use shoal_protocol::protocol::{BlockerDone, RetryStart};
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: QueueMethod,
    caller: &Caller,
) -> Result<Answer> {
    if let Some(machine) = entry_elsewhere(manager, &method).await? {
        return on_entry_machine(manager, &machine, method, caller).await;
    }
    Ok(Answer::Body(match method {
        QueueMethod::QueueHold { entry } => {
            let manager = manager.clone();
            return Ok(Answer::connection(move |stream, request_id, guard| {
                queued_starts::hold(stream, request_id, manager.agents.clone(), entry, guard)
            }));
        }
        QueueMethod::AwaitPlace { entry } => {
            manager.agents.await_restored_place(&entry).await?;
            Body::Ok
        }
        QueueMethod::RestoreHere { execution, place } => {
            let manager = manager.clone();
            return Ok(Answer::wait(async move {
                let restore = manager.agents.restore_here(&*manager, &execution, &place);
                Ok(Body::RestoreHere(restore.await?))
            }));
        }
        QueueMethod::AdmitCommand {
            space,
            command,
            configured,
            now,
            admit_as,
            arrived_at,
        } => {
            let manager = manager.clone();
            let request = CommandRequest {
                space,
                command,
                configured,
                now,
                admit_as,
                arrived_at,
                caller: caller.clone(),
            };
            return Ok(Answer::connection(move |stream, request_id, guard| {
                let agents = manager.agents.clone();
                admit_command(stream, request_id, agents, manager, request, guard)
            }));
        }
        QueueMethod::HandRun { space, run } => {
            let handed = (&space, *run);
            let Some((started, exit)) = manager.agents.hand_run(&**manager, caller, handed).await?
            else {
                return Ok(Answer::Body(Body::Handing(Handing::Attached)));
            };
            manager.watch_runner(started.run.clone(), exit);
            Body::Handing(Handing::Started(started))
        }
        QueueMethod::FollowRun { run } => {
            let manager = manager.clone();
            return Ok(Answer::connection(move |stream, request_id, guard| {
                handed_runs::follow(stream, request_id, manager, run, guard)
            }));
        }
        QueueMethod::EndRun { run, result } => {
            (manager.agents)
                .end_run(&**manager, caller, run, result)
                .await?;
            Body::Ok
        }
        QueueMethod::QueueAgent {
            workspace,
            launch,
            blockers,
            pr,
        } => {
            let entry = manager.agents.queue_agent(
                &**manager,
                &workspace,
                *launch,
                shoal_daemon_base::blockers::WorkerBlockers {
                    named: blockers,
                    ..Default::default()
                },
                pr,
            );
            Body::QueueEntry(entry.await?)
        }
        QueueMethod::ListQueue => {
            Body::QueueEntries(manager.coordination.visible_queue(&**manager).await?)
        }
        QueueMethod::ListMachineQueue(location) => {
            return Ok(listing::read(manager, caller, Some(location)).await);
        }
        QueueMethod::ListQueueEverywhere => return Ok(listing::read(manager, caller, None).await),
        QueueMethod::QueuedPlan { entry } => {
            Body::QueuedPlan(manager.agents.queued_plan(&entry).await?)
        }
        QueueMethod::QueueTarget { selector } => Body::QueueTarget(
            (manager.coordination)
                .queue_target(&**manager, caller, &selector)
                .await?,
        ),
        QueueMethod::OpenStart { entry } => Body::QueuedPlan(
            manager
                .agents
                .open_queued_start(&**manager, &entry, caller)
                .await?,
        ),
        QueueMethod::QueueRemove { entry, .. } => Body::QueueEntry(
            manager
                .agents
                .queue_remove(&**manager, &entry, caller)
                .await?,
        ),
        QueueMethod::QueueStart { entry, here, .. } => {
            let entry = manager.agents.queue_start(&**manager, &entry, here).await?;
            if entry.kind == QueueKind::Restore
                && let Some(space) = entry.space()
            {
                (manager.agents.record_user_interaction(
                    &**manager,
                    caller,
                    &SpaceSelector::id(space),
                ))
                .await;
            }
            Body::QueueEntry(entry)
        }
        QueueMethod::QueueClaim { entry } => {
            Body::QueueEntry(manager.agents.queue_claim(&**manager, &entry).await?)
        }
        QueueMethod::StartedLaunch { entry } => {
            Body::StartedLaunch(manager.agents.started_launch(&entry).await?)
        }
        QueueMethod::QueueAttach { entry, space } => {
            manager
                .agents
                .queue_attach(&**manager, &entry, &space)
                .await?;
            Body::Ok
        }
        QueueMethod::QueueFail { entry, error, code } => {
            manager
                .agents
                .end_failed_start(&**manager, &entry, &error, code.as_ref())
                .await?;
            Body::Ok
        }
        QueueMethod::QueueRetry { entry, start } => {
            let entry = manager
                .agents
                .retry_failed_launch(&**manager, &entry, start)
                .await?;
            // A restore the user makes is their interaction with its agent,
            // as a stopped agent's is.
            if let Some(space) = entry.space() {
                (manager.agents.record_user_interaction(
                    &**manager,
                    caller,
                    &SpaceSelector::id(space),
                ))
                .await;
            }
            Body::QueueEntry(entry)
        }
        // The hub answers it while the space waits in its pool; a machine
        // that records the space has claimed it, so it waits no more.
        QueueMethod::CancelPooled { space } => {
            let message = format!(
                "space {space} no longer waits in the hub's pool: a machine claimed it; remove it with shoal rm"
            );
            return Err(Refusal::new(Reason::NotFound, message).into());
        }
        QueueMethod::GrantPooled { space, .. } => {
            let message = format!(
                "space {space} no longer waits in the hub's pool: a machine claimed it; shoal queue start starts it there"
            );
            return Err(Refusal::new(Reason::NotFound, message).into());
        }
        QueueMethod::BlockerDone { space } => {
            let space = manager.spaces.space(&space).await?;
            let done = manager.agents.done_here(&**manager, &space.id).await?;
            Body::BlockerDone(BlockerDone { done })
        }
    }))
}

/// Refuse `caller` what `method` asks of the hub where this machine checks
/// it first: the start now of a CI job that waits in the hub's pool, unless
/// the caller's scope reaches a space the job's run is for, as this machine
/// links them.
pub(super) async fn checked_before_routing(
    manager: &Manager,
    caller: &Caller,
    method: &QueueMethod,
) -> Result<()> {
    let QueueMethod::GrantPooled { space, .. } = method else {
        return Ok(());
    };
    let Some(task) = manager.hub.pooled_job(manager, space).await? else {
        return Ok(());
    };
    let (_, job) = manager.runner.pooled_job_here(manager, &task).await?;
    (manager.coordination)
        .ensure_job_reached(manager, caller, &job)
        .await
}

/// Refuse `caller` running `command` in `space` at once, whatever the
/// limits, unless its permissions allow it or an approval does.
async fn authorize_run_now(
    manager: &Manager,
    caller: &Caller,
    space: &mut SpaceSelector,
    command: &shoal_protocol::runs::CommandKey,
) -> Result<()> {
    // An out-of-reach space must ask for no approval.
    confine_target(manager, caller, space, Need::Control).await?;
    let repository = manager.spaces.space(space).await?.repository_id().cloned();
    let start = format!("run {command} now");
    (manager.coordination)
        .authorize_ahead_of_queue(manager, caller, start, repository)
        .await
}

/// The other joined machine whose queue holds the entry `method` names.
async fn entry_elsewhere(manager: &Manager, method: &QueueMethod) -> Result<Option<Member>> {
    let machine = method.entry_machine().map(MemberId::as_str);
    manager.hub.other_machine(manager, machine).await
}

/// The answer of `machine`, whose queue holds the entry `method` names,
/// which decides it for `caller` as it decides its own callers' requests.
async fn on_entry_machine(
    manager: &Manager,
    machine: &Member,
    method: QueueMethod,
    caller: &Caller,
) -> Result<Answer> {
    ensure!(
        !matches!(method, QueueMethod::QueueStart { here: true, .. }),
        "a start in the caller's own process starts an entry of this machine"
    );
    let operation = Operation::Queue(method.on_entry_machine());
    let answer = manager.hub.ask_machine(manager, machine, operation, caller);
    let body = answer
        .await
        .map_err(|error| refused_there(machine, error))?;
    Ok(Answer::Body(body))
}

/// `machine`'s refusal `error`, which keeps saying that the entry it names
/// is absent there, as its queue may have given the entry's work back to
/// the hub's pool.
fn refused_there(machine: &Member, error: anyhow::Error) -> anyhow::Error {
    let absent = (error.downcast_ref::<RemoteError>())
        .is_some_and(|remote| remote.code == ErrorCode::NotFound);
    let error = error.context(format!("machine {}", machine.name));
    match absent {
        true => Refusal::wrap(Reason::NotFound, error),
        false => error,
    }
}

impl Checked for QueueMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::CancelPooled { .. } | Self::GrantPooled { .. } | Self::BlockerDone { .. } => {
                Some(TargetCheck::Space)
            }
            Self::QueueAgent { .. } | Self::AdmitCommand { .. } | Self::HandRun { .. } => {
                Some(TargetCheck::Workspace)
            }
            Self::ListQueue
            | Self::ListMachineQueue(_)
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::QueueTarget { .. }
            | Self::OpenStart { .. }
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::RestoreHere { .. }
            | Self::AwaitPlace { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::FollowRun { .. }
            | Self::EndRun { .. } => None,
        }
    }
}

impl Scoped for QueueMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        // The machine whose queue holds the entry checks the caller there.
        if entry_elsewhere(manager, self).await?.is_some() {
            return Ok(None);
        }
        Ok(match self {
            // Each answer confines the entries to those below the caller.
            QueueMethod::ListQueue
            | QueueMethod::ListMachineQueue(_)
            | QueueMethod::ListQueueEverywhere
            | QueueMethod::QueueTarget { .. }
            | QueueMethod::QueueRemove { .. } => None,
            QueueMethod::CancelPooled { space } | QueueMethod::BlockerDone { space } => Some(space),
            QueueMethod::GrantPooled { space, .. } => {
                let start = format!("start pooled space {space} now");
                (manager
                    .coordination
                    .authorize_ahead_of_queue(manager, caller, start, None))
                .await?;
                Some(space)
            }
            QueueMethod::AdmitCommand {
                space,
                command,
                now,
                ..
            } => {
                if *now {
                    authorize_run_now(manager, caller, space, command).await?;
                }
                Some(space)
            }
            QueueMethod::HandRun { space, run } => {
                if run.now {
                    authorize_run_now(manager, caller, space, &run.key).await?;
                }
                Some(space)
            }
            // The agent's space, whose restore the caller would carry out.
            QueueMethod::RestoreHere { execution, .. } => {
                if let Some(space) = manager.agents.restored_space(execution) {
                    let mut space = SpaceSelector::id(&space);
                    confine_target(manager, caller, &mut space, Need::Control).await?;
                }
                None
            }
            // A run belongs to its space: its clients and its runner act
            // there.
            QueueMethod::FollowRun { run } | QueueMethod::EndRun { run, .. } => {
                let space = manager.agents.handed_run_space(run)?;
                let mut space = SpaceSelector::id(&space);
                confine_target(manager, caller, &mut space, Need::Control).await?;
                None
            }
            QueueMethod::QueueAgent {
                workspace, launch, ..
            } => {
                let (mode, given) = (launch.mode.as_ref(), &launch.narrowing);
                let target = manager
                    .coordination
                    .worker_target(manager, caller, workspace, mode, given);
                let target = target.await?;
                if launch.now {
                    (manager
                        .coordination
                        .authorize_start_ahead_of_queue(manager, caller, "start", target))
                    .await?;
                }
                Some(target)
            }
            // A space's own failed launch restores as its stopped agent
            // does: only from the spaces above it.
            QueueMethod::QueueRetry { entry, start } => {
                let repository = manager
                    .coordination
                    .reached_entry(manager, caller, entry)
                    .await?
                    .repository_id;
                if *start == RetryStart::Now {
                    let start = format!("start queue entry {entry} now");
                    (manager
                        .coordination
                        .authorize_ahead_of_queue(manager, caller, start, repository))
                    .await?;
                }
                None
            }
            QueueMethod::QueueStart { entry, .. } => {
                let id = entry.clone().into();
                let repository = manager
                    .coordination
                    .reached_entry(manager, caller, &id)
                    .await?
                    .repository_id;
                let start = format!("start queue entry {entry} now");
                (manager
                    .coordination
                    .authorize_ahead_of_queue(manager, caller, start, repository))
                .await?;
                None
            }
            // A caller holds, claims, reads, opens, fails and attaches the
            // launches it starts itself, which its scope reaches.
            QueueMethod::QueueHold { entry }
            | QueueMethod::QueueClaim { entry }
            | QueueMethod::QueuedPlan { entry }
            | QueueMethod::OpenStart { entry }
            | QueueMethod::AwaitPlace { entry }
            | QueueMethod::QueueFail { entry, .. } => {
                manager
                    .coordination
                    .ensure_entry_reached(manager, caller, entry)
                    .await?;
                None
            }
            QueueMethod::QueueAttach { entry, space } => {
                manager
                    .coordination
                    .ensure_entry_reached(manager, caller, entry)
                    .await?;
                Some(space)
            }
            QueueMethod::StartedLaunch { entry } => {
                manager
                    .coordination
                    .ensure_started_launch_reached(manager, caller, entry)
                    .await?;
                None
            }
        })
    }

    fn need(&self) -> Need {
        match self {
            QueueMethod::ListQueue
            | QueueMethod::ListMachineQueue(_)
            | QueueMethod::ListQueueEverywhere
            | QueueMethod::QueuedPlan { .. }
            | QueueMethod::QueueTarget { .. }
            | QueueMethod::BlockerDone { .. } => Need::ReadControlled(Reading::Only),
            QueueMethod::QueueAgent { .. }
            | QueueMethod::OpenStart { .. }
            | QueueMethod::QueueRemove { .. }
            | QueueMethod::QueueStart { .. }
            | QueueMethod::QueueClaim { .. }
            | QueueMethod::StartedLaunch { .. }
            | QueueMethod::QueueHold { .. }
            | QueueMethod::RestoreHere { .. }
            | QueueMethod::AwaitPlace { .. }
            | QueueMethod::QueueAttach { .. }
            | QueueMethod::QueueFail { .. }
            | QueueMethod::QueueRetry { .. }
            | QueueMethod::CancelPooled { .. }
            | QueueMethod::GrantPooled { .. }
            | QueueMethod::AdmitCommand { .. }
            | QueueMethod::HandRun { .. }
            | QueueMethod::FollowRun { .. }
            | QueueMethod::EndRun { .. } => Need::Control,
        }
    }
}

#[cfg(test)]
mod tests;
