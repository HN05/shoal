use shoal_ids::member_ids::MemberId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::run_ids::RunId;
use shoal_protocol::handed_runs::{HandedRun, Handing, RunEnd, RunResult};
use shoal_protocol::queue::WorkerStart;

use anyhow::Result;

use crate::connection::{Daemon, pages, request};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    model::{QueueEntry, QueueTarget, QueuedPlan, Queues},
    protocol::QueueMethod,
};

#[cfg(not(target_arch = "wasm32"))]
mod admission;
#[cfg(not(target_arch = "wasm32"))]
mod hold;

#[cfg(not(target_arch = "wasm32"))]
pub use admission::CommandAdmission;
#[cfg(not(target_arch = "wasm32"))]
pub use hold::Hold;

/// Queue the worker `start` describes, which the daemon resolves under its
/// workspace's settings and starts detached once admitted, and return its
/// entry.
pub async fn start_agent(daemon: &impl Daemon, start: WorkerStart) -> Result<QueueEntry> {
    let WorkerStart {
        workspace,
        launch,
        blockers,
        pr,
    } = start;
    let method = QueueMethod::QueueAgent {
        workspace,
        launch: Box::new(launch),
        blockers,
        pr,
    };
    request(daemon, method).await
}

pub async fn entries(daemon: &impl Daemon) -> Result<Vec<QueueEntry>> {
    request(daemon, QueueMethod::ListQueue).await
}

pub async fn plan(daemon: &impl Daemon, entry: QueueEntryId) -> Result<QueuedPlan> {
    request(daemon, QueueMethod::QueuedPlan { entry }).await
}

/// What `selector` names among the waiting work this process reaches on
/// every joined machine, as [`QueueMethod::QueueTarget`] resolves it.
pub async fn target(daemon: &impl Daemon, selector: String) -> Result<QueueTarget> {
    request(daemon, QueueMethod::QueueTarget { selector }).await
}

/// Have the daemon open the space of the starting launch `entry` for the
/// agent this process runs there now, and return its plan.
pub async fn open_start(daemon: &impl Daemon, entry: QueueEntryId) -> Result<QueuedPlan> {
    request(daemon, QueueMethod::OpenStart { entry }).await
}

/// Start the entry `entry` names by ID, of this machine's queue or of the
/// joined machine `machine`'s, now, whatever waits before it.
pub async fn start(
    daemon: &impl Daemon,
    entry: String,
    machine: Option<MemberId>,
) -> Result<QueueEntry> {
    let here = false;
    request(
        daemon,
        QueueMethod::QueueStart {
            entry,
            here,
            machine,
        },
    )
    .await
}

/// Mark the waiting launch `entry` starting for this process, which starts
/// it itself, now, whatever waits before it, and holds its slot.
pub async fn start_here(daemon: &impl Daemon, entry: &QueueEntryId) -> Result<QueueEntry> {
    let (entry, here, machine) = (entry.to_string(), true, None);
    request(
        daemon,
        QueueMethod::QueueStart {
            entry,
            here,
            machine,
        },
    )
    .await
}

/// Start the launch `entry`, which this process holds, here once its
/// workspace is prepared: at once when its start asked for that, else when
/// the limits admit it now; one they do not stays waiting for the queue.
pub async fn claim(daemon: &impl Daemon, entry: &QueueEntryId) -> Result<QueueEntry> {
    let entry = entry.clone();
    request(daemon, QueueMethod::QueueClaim { entry }).await
}

/// Return the starting restore `entry`, whose start found that a terminal
/// restores the place its agent ran in, to the queue, held a short while
/// for that place to carry it out.
pub async fn await_place(daemon: &impl Daemon, entry: &QueueEntryId) -> Result<()> {
    let entry = entry.clone();
    request(daemon, QueueMethod::AwaitPlace { entry }).await
}

/// Carry out, in `place`, the queued restore of the agent that ran there as
/// `execution`. The daemon answers once admission starts the restore, which
/// the caller then runs, or with why it restores no agent there.
pub async fn restore_here(
    daemon: &impl Daemon,
    execution: &shoal_ids::execution_ids::ExecutionId,
    place: &shoal_protocol::sessions::Origin,
) -> Result<shoal_protocol::queue::restore_here::RestoreHere> {
    let (execution, place) = (execution.clone(), place.clone());
    request(daemon, QueueMethod::RestoreHere { execution, place }).await
}

/// The workspace the launch `entry`, which left the queue, started its
/// agent in, while the daemon still knows it.
pub async fn started_workspace(
    daemon: &impl Daemon,
    entry: QueueEntryId,
) -> Result<Option<shoal_ids::space_ids::SpaceId>> {
    request(daemon, QueueMethod::StartedLaunch { entry }).await
}

pub async fn remove(
    daemon: &impl Daemon,
    entry: String,
    machine: Option<MemberId>,
) -> Result<QueueEntry> {
    request(daemon, QueueMethod::QueueRemove { entry, machine }).await
}

/// Take the start of `space` out of the hub's pool while it still waits
/// there; refused once a machine claimed it.
pub async fn cancel_pooled(daemon: &impl Daemon, space: SpaceSelector) -> Result<()> {
    request(daemon, QueueMethod::CancelPooled { space }).await
}

/// Grant the start or CI job of `space`, while it waits in the hub's pool,
/// to the machine `machine` names, else the one the hub's placement policy
/// picks, which records it and starts its agent or job at once.
pub async fn grant_pooled(
    daemon: &impl Daemon,
    space: SpaceSelector,
    machine: Option<shoal_protocol::hub::MachineSelector>,
) -> Result<shoal_protocol::hub::pool::PoolAnswer> {
    request(daemon, QueueMethod::GrantPooled { space, machine }).await
}

/// Every joined machine's queue, this machine's first.
pub async fn everywhere(daemon: &impl Daemon) -> Result<Queues> {
    let parts = pages(daemon, QueueMethod::ListQueueEverywhere).await?;
    Ok(Queues::from_parts(parts))
}

pub async fn on_machine(
    daemon: &impl Daemon,
    location: shoal_protocol::hub::Location,
) -> Result<Queues> {
    let parts = pages(daemon, QueueMethod::ListMachineQueue(location)).await?;
    Ok(Queues::from_parts(parts))
}

/// Record `space` as the workspace the starting `entry` opened, or the
/// existing one the waiting launch `entry` opens, or the chat the launch
/// `entry` starts its agent in.
pub async fn attach(daemon: &impl Daemon, entry: QueueEntryId, space: SpaceSelector) -> Result<()> {
    request(daemon, QueueMethod::QueueAttach { entry, space }).await
}

/// Free the slot of the starting `entry`, whose launch failed with `error`,
/// with the code of the daemon's refusal that failed it; the daemon tells
/// the user, or waits a passing failure out.
pub async fn fail(daemon: &impl Daemon, entry: QueueEntryId, error: &anyhow::Error) -> Result<()> {
    let code = (error.downcast_ref::<shoal_protocol::protocol::RemoteError>())
        .map(|remote| remote.code.clone());
    let error = format!("{error:#}");
    request(daemon, QueueMethod::QueueFail { entry, error, code }).await
}

pub async fn retry(
    daemon: &impl Daemon,
    entry: QueueEntryId,
    start: shoal_protocol::protocol::RetryStart,
) -> Result<QueueEntry> {
    request(daemon, QueueMethod::QueueRetry { entry, start }).await
}

#[cfg(test)]
mod tests;

/// Offer `run` in `space` to a runner the daemon starts, which runs it
/// apart from this process's tree where this process is an agent's, and
/// return where the daemon put it.
pub async fn hand_run(
    daemon: &impl Daemon,
    space: SpaceSelector,
    run: HandedRun,
) -> Result<Handing> {
    let run = Box::new(run);
    request(daemon, QueueMethod::HandRun { space, run }).await
}

/// Follow `run` until it ends, across daemon restarts, and return how it
/// ended. Ending this process before cancels the run, unless Shoal stopped
/// the agent that runs it.
pub async fn follow_run(daemon: &impl Daemon, run: &RunId) -> Result<RunEnd> {
    let method = || QueueMethod::FollowRun { run: run.clone() };
    RunEnd::try_from(crate::connection::await_reply(daemon, method, false).await?)
}

/// From the runner of `run`: the run ended with `result`.
pub async fn end_run(daemon: &impl Daemon, run: RunId, result: RunResult) -> Result<()> {
    request(daemon, QueueMethod::EndRun { run, result }).await
}
