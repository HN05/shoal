//! The daemon's answers to [`QueueMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use shoal_ids::{member_ids::MemberId, queue_entry_ids::QueueEntryId};
use shoal_protocol::hub::{MachineSelector, Member};

use super::super::{
    Manager,
    answer::Answer,
    queued_starts,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::model::{QueueEntry, Queues};
use crate::protocol::{Body, Operation, QueueMethod};
use crate::refusal::{Reason, Refusal};
use crate::state::{QueueKind, QueueState};
use shoal_agents::queue::commands::{CommandRequest, admit_command};
use shoal_protocol::protocol::RetryStart;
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
        QueueMethod::AdmitCommand {
            space,
            command,
            now,
            admit_as,
        } => {
            let manager = manager.clone();
            let request = CommandRequest {
                space,
                command,
                now,
                admit_as,
            };
            return Ok(Answer::connection(move |stream, request_id, guard| {
                let agents = manager.agents.clone();
                admit_command(stream, request_id, agents, manager, request, guard)
            }));
        }
        QueueMethod::QueueAgent {
            workspace,
            launch,
            blockers,
            pr,
        } => {
            let entry = manager
                .agents
                .queue_agent(&**manager, &workspace, *launch, blockers, pr);
            Body::QueueEntry(entry.await?)
        }
        QueueMethod::ListQueue => {
            Body::QueueEntries(manager.coordination.visible_queue(&**manager).await?)
        }
        QueueMethod::ListQueueEverywhere => {
            let queues = manager
                .coordination
                .queues_everywhere(&**manager, caller)
                .await;
            let parts = queues.map(Queues::into_parts);
            return Ok(Answer::pages(parts, Body::QueuesEverywhere));
        }
        QueueMethod::QueuedPlan { entry } => {
            Body::QueuedPlan(manager.agents.queued_plan(&entry).await?)
        }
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
        QueueMethod::SetPriority { space, priority } => Body::Prioritized(
            manager
                .spaces
                .set_priority(&**manager, caller, &space, priority)
                .await?,
        ),
        // The hub answers it while the space waits in its pool; a machine
        // that records the space has claimed it, so it waits no more.
        QueueMethod::CancelPooled { space } => {
            let message = format!(
                "space {space} no longer waits in the hub's pool: a machine claimed it; remove it with shoal rm"
            );
            return Err(Refusal::new(Reason::NotFound, message).into());
        }
        QueueMethod::StartPooled { space } => {
            let entry = manager.hub.claim_pooled_job(&**manager, &space).await?;
            Body::QueueEntry(start_claimed_job(manager, &entry).await?)
        }
        QueueMethod::GrantPooled { space, .. } => {
            let message = format!(
                "space {space} no longer waits in the hub's pool: a machine claimed it; shoal queue start starts its agent there"
            );
            return Err(Refusal::new(Reason::NotFound, message).into());
        }
    }))
}

/// Start the entry `id` of the pooled job this machine just claimed now. The
/// claim queued it and woke admission, which may have started it already.
async fn start_claimed_job(manager: &Manager, id: &QueueEntryId) -> Result<QueueEntry> {
    let refused = match manager
        .agents
        .queue_start(manager, id.as_str(), false)
        .await
    {
        Ok(started) => return Ok(started),
        Err(error) => error,
    };
    let entries = manager.agents.queue_entries(manager).await?;
    (entries.into_iter())
        .find(|entry| &entry.id == id && entry.state == QueueState::Starting)
        .ok_or(refused)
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
        .with_context(|| format!("machine {}", machine.name))?;
    Ok(Answer::Body(body))
}

impl Checked for QueueMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::SetPriority { .. } | Self::CancelPooled { .. } | Self::GrantPooled { .. } => {
                Some(TargetCheck::Space)
            }
            Self::QueueAgent { .. } | Self::AdmitCommand { .. } => Some(TargetCheck::Workspace),
            Self::ListQueue
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::OpenStart { .. }
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::StartPooled { .. } => None,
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
            | QueueMethod::ListQueueEverywhere
            | QueueMethod::QueueRemove { .. } => None,
            QueueMethod::SetPriority { space, .. } | QueueMethod::CancelPooled { space } => {
                Some(space)
            }
            QueueMethod::GrantPooled { space, machine } => {
                let start = format!("start pooled space {space} now");
                (manager
                    .coordination
                    .authorize_beyond_limits(manager, caller, start, None))
                .await?;
                // The hub reads the name another machine knows this one by.
                if *machine == Some(MachineSelector::This) {
                    let this = manager.hub.this_machine(manager).await?;
                    let this = this.context("this machine joined no hub")?;
                    *machine = Some(MachineSelector::Named(this.id.to_string()));
                }
                Some(space)
            }
            QueueMethod::AdmitCommand {
                space,
                command,
                now,
                ..
            } => {
                if *now {
                    let repository = manager.spaces.space(space).await?.repository_id().cloned();
                    let start = format!("run {command} now");
                    (manager
                        .coordination
                        .authorize_beyond_limits(manager, caller, start, repository))
                    .await?;
                }
                Some(space)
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
                        .authorize_start_beyond_limits(manager, caller, "start", target))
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
                        .authorize_beyond_limits(manager, caller, start, repository))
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
                    .authorize_beyond_limits(manager, caller, start, repository))
                .await?;
                None
            }
            // A start beyond the limits takes the permission to give one
            // in the job's repository, and its scope must reach the job as
            // it would reach the job's entry here, before the claim.
            QueueMethod::StartPooled { space } => {
                let task = manager.hub.pooled_job(manager, space).await?;
                let (repository, job) = manager.runner.pooled_job_here(manager, &task).await?;
                (manager.coordination)
                    .ensure_job_reached(manager, caller, &job)
                    .await?;
                let start = format!("start the pooled job of space {space} now");
                (manager.coordination.authorize_beyond_limits(
                    manager,
                    caller,
                    start,
                    Some(repository),
                ))
                .await?;
                None
            }
            // A caller holds, claims, reads, opens, fails and attaches the
            // launches it starts itself, which its scope reaches.
            QueueMethod::QueueHold { entry }
            | QueueMethod::QueueClaim { entry }
            | QueueMethod::QueuedPlan { entry }
            | QueueMethod::OpenStart { entry }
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
}

#[cfg(test)]
mod tests;
