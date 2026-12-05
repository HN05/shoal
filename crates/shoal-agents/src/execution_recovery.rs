//! A stopped wrapper's wait for its restore: until its processes are proven
//! stopped and the agent queue admits the restore, or only for the proof after
//! `shoal restart`. Failed ownership checks never authorize a replacement
//! process.
use crate::control::ProtectionExt;
use crate::execution::recovery::RecordExt as _;
use anyhow::{Context, Result, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use std::{io::ErrorKind, time::Duration};

use shoal_core::ai::SkillDirectory;
use tokio::sync::{OwnedRwLockReadGuard, mpsc, watch};

use crate::Agents;
use crate::config::permissions::PermissionsConfig;
use crate::control::Pause;
use crate::control::Protection;
use crate::daemon::Daemon;
use crate::execution::recovery;
use crate::execution_connection::Controls;
use crate::executions::StopRequest;
use crate::log;
use crate::model::PortReservation;
use crate::protocol::Control;
use crate::protocol::ExecutionEvent;
use crate::protocol::timing;
use crate::queue::Grant;
use crate::queue::RestoreLink;
use shoal_protocol::agent_ends::EndCause;

pub enum Action {
    Resume(Resumed),
    Stop(Cancel),
    Finished(crate::execution_connection::Exit),
}

/// A resume of the waiting agent: the workspace's ports, the narrowing its
/// saved record gives it in place of the one it ran with, from a permission
/// change made while it waited, and the record it restores from, which the
/// daemon claims, so such changes stay out until the restored agent starts.
pub struct Resumed {
    pub ports: Vec<PortReservation>,
    pub narrowing: Option<PermissionsConfig>,
    pub saved: Option<Box<recovery::LastSession>>,
}

/// A cancelled restore, as the wrapper reports it.
pub struct Cancel {
    /// Why, which the wrapper shows, if the daemon gives a cause.
    pub cause: Option<EndCause>,
    /// Removal cancelled it, and the removal record keeps the agent.
    pub removed: bool,
    /// A stop someone requested cancelled it, rather than Shoal on its own.
    requested: bool,
    /// The agent continues in the place it waited in.
    keep_place: bool,
}

impl Cancel {
    fn because(cause: EndCause) -> Self {
        Self {
            cause: Some(cause),
            removed: false,
            requested: false,
            keep_place: false,
        }
    }

    /// The cancellation of a stop request, such as `shoal stop` or removal.
    fn requested(request: Option<StopRequest>) -> Self {
        Self {
            removed: request
                .as_ref()
                .is_some_and(StopRequest::keeps_removed_agents),
            keep_place: request.as_ref().is_some_and(|request| request.keeps_place),
            cause: request.map(|request| request.cause),
            requested: true,
        }
    }

    /// Why Shoal cancelled the restore on its own, which the agent's exit
    /// alert reports; none for a stop someone requested, who knows of it.
    pub fn unrequested_cause(&self) -> Option<&EndCause> {
        self.cause.as_ref().filter(|_| !self.requested)
    }

    /// The control that tells the waiting wrapper.
    pub fn control(self) -> Control {
        Control::Stop {
            cause: self.cause,
            removed: self.removed,
            keep_place: self.keep_place,
        }
    }
}

/// The wrapper of a paused execution: what reaches it with what holds its
/// restore back, when its release reads that, the narrowing its agent runs
/// under, and whether it restores the agent under another.
pub struct Wrapper<'a> {
    /// What reaches the wrapper, which hears what saved its agent.
    pub controls: &'a Controls,
    pub notices: Option<&'a Controls>,
    pub runs_under: Option<PermissionsConfig>,
    pub takes_narrowing: bool,
    /// The skill directory the agent's tool reads where the wrapper starts
    /// it again, when this daemon gave its plan.
    pub skills: Option<&'a SkillDirectory>,
}

/// `hold` is the operation guard that holds back a daemon update while the
/// wrapper waits, which a wait for an update lets go of.
#[expect(
    clippy::too_many_arguments,
    reason = "the wrapper's state, beside the service and the daemon"
)]
pub async fn pause(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution_id: &ExecutionId,
    workspace_id: &SpaceId,
    incoming: &mut mpsc::Receiver<Result<ExecutionEvent>>,
    stop: &mut watch::Receiver<bool>,
    wrapper: Wrapper<'_>,
    hold: &mut Option<OwnedRwLockReadGuard<()>>,
) -> Result<Action> {
    let Wrapper {
        controls,
        notices,
        runs_under,
        takes_narrowing,
        skills,
    } = wrapper;
    let resumes = Resumes {
        agents,
        daemon,
        execution_id,
        workspace_id,
        runs_under,
        takes_narrowing,
        skills,
    };
    if agents.restart_requested(execution_id).await {
        return restart(resumes, controls, incoming, stop, notices).await;
    }
    let Some(protection) = agents.agent_overload(execution_id).await else {
        return Ok(Action::Stop(requested_cancel(agents, execution_id).await));
    };
    let follows_policy = protection.follows_overload_recovery();
    // Stop survivors before anything can cancel the restore, so every outcome
    // leaves only processes Shoal cannot stop. The wrapper finishes on each,
    // and the daemon's completion scan decides whether they leave it unknown.
    let mut stopped = Some(
        agents
            .pause_agent_execution(
                daemon,
                execution_id,
                workspace_id,
                timing::PROCESS_PROOF_TIMEOUT,
            )
            .await,
    );
    let mut setbacks = Setbacks::default();
    loop {
        let ready = tokio::select! {
            biased;
            action = interrupted(resumes, controls, incoming, stop) => return action,
            () = recovery_disabled(agents), if follows_policy => {
                return Ok(Action::Stop(Cancel::because(EndCause::RecoveryDisabled)));
            }
            ready = async {
                setbacks.wait().await;
                let waiting = Waiting { agents, daemon, execution_id, workspace_id, notices };
                waiting.admit(&protection, stopped.take(), hold).await
            } => ready,
        };
        let resume = async {
            let Some(grant) = ready? else {
                return Ok(cancelled_as_done());
            };
            ensure!(
                !follows_policy || agents.config.current().machine.overload.recovery.enabled,
                "overload recovery was disabled while the agent waited"
            );
            prepare_resume(resumes, grant, &protection).await
        }
        .await;
        match resume {
            Ok(action) => return Ok(action),
            Err(error) if waits_out(&error) => setbacks.note(&error),
            Err(error) => return Ok(restore_failed(error)),
        }
    }
}

/// The stopped agent of `execution_id` in the space `workspace_id`, whose
/// wrapper hears through `notices` what holds its restore back.
struct Waiting<'a> {
    agents: &'a Agents,
    daemon: &'a dyn Daemon,
    execution_id: &'a ExecutionId,
    workspace_id: &'a SpaceId,
    notices: Option<&'a Controls>,
}

impl Waiting<'_> {
    /// Wait until the agent's restore after `protection` stopped it is
    /// admitted once its processes are, or `None` when `shoal done` leaves
    /// it nothing to do. `paused` is how the first attempt's pause of the
    /// agent went; a later attempt pauses it again.
    async fn admit(
        self,
        protection: &Protection,
        paused: Option<Result<Pause>>,
        hold: &mut Option<OwnedRwLockReadGuard<()>>,
    ) -> Result<Option<Grant>> {
        let Self {
            agents,
            daemon,
            execution_id,
            workspace_id,
            notices,
        } = self;
        let stopped = match paused {
            Some(paused) => paused?,
            None => {
                let patience = timing::PROCESS_PROOF_TIMEOUT;
                (agents.pause_agent_execution(daemon, execution_id, workspace_id, patience)).await?
            }
        };
        if agents
            .done_cancels_restore(daemon, workspace_id, protection)
            .await?
        {
            return Ok(None);
        }
        // Take a place in the agent queue as the agent stops, so restores and
        // launches start in the order they arrived.
        agents.queue_agent_restore(daemon, execution_id).await?;
        await_stopped(agents, daemon, execution_id, workspace_id, stopped, notices).await?;
        // Every process the agent left has stopped writing.
        daemon
            .checkpoints()
            .checkpoint_after_agent(workspace_id)
            .await;
        let link = agents.agent_queue.link_restore(execution_id);
        admit_restore(agents, daemon, &link, workspace_id, hold)
            .await
            .map(Some)
    }
}

/// Whether `error` comes from what a protection stop's restore waits out,
/// a full disk or exhausted memory, such as a store that cannot write while
/// free disk space is low, which the restore outlives by trying again.
fn waits_out(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        if let Some(rusqlite::Error::SqliteFailure(failure, _)) = cause.downcast_ref() {
            return matches!(
                failure.code,
                rusqlite::ErrorCode::DiskFull | rusqlite::ErrorCode::OutOfMemory
            );
        }
        cause.downcast_ref::<std::io::Error>().is_some_and(|error| {
            matches!(
                error.kind(),
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::OutOfMemory
            )
        })
    })
}

/// How long a restore that what it waits out set back waits before it
/// tries again.
const SETBACK_RETRY_INTERVAL: Duration = Duration::from_secs(30);

/// The errors a protection stop's restore waited out, logging each kind
/// once rather than on every attempt while the condition lasts.
#[derive(Default)]
struct Setbacks {
    last: Option<String>,
}

impl Setbacks {
    /// Wait before trying again after a setback; the first attempt waits
    /// for none.
    async fn wait(&self) {
        if self.last.is_some() {
            tokio::time::sleep(SETBACK_RETRY_INTERVAL).await;
        }
    }

    fn note(&mut self, error: &anyhow::Error) {
        let message = format!("{error:#}");
        if self.last.as_ref() != Some(&message) {
            log!("agent recovery tries again: {message}");
        }
        self.last = Some(message);
    }
}

/// Restore an agent `shoal restart` stopped once its processes are proven
/// stopped, here or in a new wrapper, ending the restart when it does
/// neither. A requested stop ended it already, unless it is the shutdown's
/// that leaves it to the next daemon; a new wrapper carries on one that this
/// wrapper handed over.
async fn restart(
    resumes: Resumes<'_>,
    controls: &Controls,
    incoming: &mut mpsc::Receiver<Result<ExecutionEvent>>,
    stop: &mut watch::Receiver<bool>,
    notices: Option<&Controls>,
) -> Result<Action> {
    let (agents, execution_id) = (resumes.agents, resumes.execution_id);
    let action = restart_once_stopped(resumes, controls, incoming, stop, notices).await;
    if let Ok(Action::Stop(cancel)) = &action
        && !cancel.requested
        && cancel.cause != Some(EndCause::RestartsElsewhere)
    {
        let reason = (cancel.cause.as_ref())
            .map_or_else(|| "the restart was cancelled".into(), ToString::to_string);
        agents.fail_restart(execution_id, reason).await;
    }
    action
}

async fn restart_once_stopped(
    resumes: Resumes<'_>,
    controls: &Controls,
    incoming: &mut mpsc::Receiver<Result<ExecutionEvent>>,
    stop: &mut watch::Receiver<bool>,
    notices: Option<&Controls>,
) -> Result<Action> {
    let (agents, daemon, execution_id, workspace_id) = (
        resumes.agents,
        resumes.daemon,
        resumes.execution_id,
        resumes.workspace_id,
    );
    let stopped = match agents
        .pause_agent_execution(
            daemon,
            execution_id,
            workspace_id,
            timing::PROCESS_PROOF_TIMEOUT,
        )
        .await
    {
        Ok(stopped) => stopped,
        Err(error) => return Ok(restore_failed(error)),
    };
    let ready = tokio::select! {
        biased;
        action = interrupted(resumes, controls, incoming, stop) => return action,
        ready = async {
            await_stopped(agents, daemon, execution_id, workspace_id, stopped, notices).await?;
            daemon.checkpoints().checkpoint_after_agent(workspace_id).await;
            anyhow::Ok(())
        } => ready,
    };
    let resume = async {
        ready?;
        agents.verify_restore_space(daemon, workspace_id).await?;
        let (in_place, change) = agents.settle_restart(execution_id).await?;
        if in_place {
            agents.give_restart_change(execution_id, change).await?;
            resumes.resume(None).await
        } else {
            hand_over(agents, execution_id, change).await
        }
    }
    .await;
    Ok(resume.unwrap_or_else(restore_failed))
}

/// Finish the wrapper of a restarted agent, keeping its record with
/// `change` made to its permissions, which a new wrapper restores once this
/// one finished. A wrapper of any release finishes on the stop that cancels
/// its restore.
async fn hand_over(
    agents: &Agents,
    execution_id: &ExecutionId,
    change: Option<crate::config::permissions::PermissionChange>,
) -> Result<Action> {
    agents.hand_over_restart(execution_id, change).await?;
    Ok(Action::Stop(Cancel::because(EndCause::RestartsElsewhere)))
}

/// Resolves when the wrapper finishes or a stop cancels the restore it waits
/// for, starting that restore when the user wakes the agent meanwhile: at
/// once, or once the agent's processes have stopped. A wrapper whose session
/// ends leaves the restore to the agent queue, telling it so through
/// `controls`, then finishes.
async fn interrupted(
    resumes: Resumes<'_>,
    controls: &Controls,
    incoming: &mut mpsc::Receiver<Result<ExecutionEvent>>,
    stop: &mut watch::Receiver<bool>,
) -> Result<Action> {
    let (agents, daemon, execution_id) = (resumes.agents, resumes.daemon, resumes.execution_id);
    let mut woken = false;
    loop {
        tokio::select! {
            biased;
            event = incoming.recv() => match event.context("execution disconnected")?? {
                ExecutionEvent::Finished { exit_code, error, .. } => {
                    let exit = crate::execution_connection::Exit { code: exit_code, error };
                    return Ok(Action::Finished(exit));
                }
                ExecutionEvent::Wake => {
                    // A key on the agent's sleep screen is the user's.
                    agents.record_agent_interaction(execution_id).await;
                    woken = !wake_restore(agents, daemon, execution_id).await;
                }
                ExecutionEvent::WaitEnded { environment } => {
                    let restorer = agents.leave_restore_to_queue(execution_id, &environment).await;
                    controls.send(&Control::Saved { restorer }).await?;
                }
                _ => return Err(anyhow::anyhow!("unexpected event while the agent waits for its restore")),
            },
            changed = stop.changed() => {
                changed?;
                return Ok(Action::Stop(requested_cancel(agents,execution_id).await));
            }
            () = tokio::time::sleep(WAKE_RETRY_INTERVAL), if woken => {
                woken = !wake_restore(agents, daemon, execution_id).await;
            }
        }
    }
}

/// How soon a wake that came while the agent still stopped tries again.
const WAKE_RETRY_INTERVAL: Duration = Duration::from_secs(1);

/// Start the waiting restore of the agent `execution_id` ran, which the user
/// woke in its place; its admission then resumes the wrapper. Whether the
/// wake is settled: `false` while the agent still stops, which leaves it to
/// try again, and a failure is logged.
async fn wake_restore(agents: &Agents, daemon: &dyn Daemon, execution_id: &ExecutionId) -> bool {
    match agents.wake_waiting_restore(daemon, execution_id).await {
        Ok(started) => started,
        Err(error) => {
            log!("agent restore not woken: {error:#}");
            true
        }
    }
}

/// Wait until the agent queue hands the restore to this wrapper over its
/// `link`. The wait may last indefinitely, such as for an update or for a
/// heavy slot a machine never frees, so it lets a daemon update through,
/// which hands the wait to the next daemon as other shutdowns do, and takes
/// `hold` back before the agent resumes.
async fn admit_restore(
    agents: &Agents,
    daemon: &dyn Daemon,
    link: &RestoreLink<'_>,
    workspace_id: &SpaceId,
    hold: &mut Option<OwnedRwLockReadGuard<()>>,
) -> Result<Grant> {
    hold.take();
    let grant = agents
        .admit_agent_restore(daemon, link, workspace_id)
        .await?;
    *hold = Some(agents.gates.owned_operation().await);
    Ok(grant)
}

fn restore_failed(error: anyhow::Error) -> Action {
    log!("agent recovery cancelled: {error:#}");
    Action::Stop(Cancel::because(EndCause::RestoreFailed {
        error: format!("{error:#}"),
    }))
}

fn cancelled_as_done() -> Action {
    Action::Stop(Cancel::because(EndCause::WorkDone))
}

/// How often a waiting restore checks again for survivors it could not stop.
const SURVIVOR_POLL_INTERVAL: Duration = Duration::from_secs(5);

/// Wait until none of the stopped agent's processes survive, since a restore
/// must not start beside them, telling the user and the wrapper's terminal
/// once what it waits for and a restart's requests what it waits for now.
async fn await_stopped(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution_id: &ExecutionId,
    workspace_id: &SpaceId,
    stopped: Pause,
    notices: Option<&Controls>,
) -> Result<()> {
    let Pause::Unproven(issue) = stopped else {
        return Ok(());
    };
    agents
        .notify_restore_waits(daemon, execution_id, &issue)
        .await;
    tell_restore_waits(notices, issue).await;
    loop {
        tokio::time::sleep(SURVIVOR_POLL_INTERVAL).await;
        match agents
            .pause_agent_execution(daemon, execution_id, workspace_id, Duration::ZERO)
            .await?
        {
            Pause::Paused => return Ok(()),
            Pause::Unproven(issue) => agents.restart_waits(execution_id, &issue).await,
        }
    }
}

/// Tell a waiting wrapper whose release reads it what `issue` holds its
/// restore back, for its terminal.
async fn tell_restore_waits(notices: Option<&Controls>, issue: String) {
    if let Some(wrapper) = notices {
        // A lost connection ends the wait through the wrapper's events.
        let _ = wrapper.send(&Control::RestoreWaits { issue }).await;
    }
}

/// A protection stop without automatic recovery still ends what the agent left
/// running outside its process group, so `shoal resume` can restore it.
pub async fn stop_survivors(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution_id: &ExecutionId,
    workspace_id: &SpaceId,
) {
    if !agents.agent_was_overloaded(execution_id).await {
        return;
    }
    match agents
        .pause_agent_execution(
            daemon,
            execution_id,
            workspace_id,
            timing::PROCESS_PROOF_TIMEOUT,
        )
        .await
    {
        Ok(Pause::Paused) => {}
        Ok(Pause::Unproven(issue)) => {
            log!("the stopped agent's processes are not proven stopped: {issue}")
        }
        Err(error) => log!("stopped agent's processes not checked: {error:#}"),
    }
}

/// A completed execution no longer needs the restore record its protection
/// stop left; removal is best effort.
pub async fn discard_handoff(agents: &Agents, execution_id: &ExecutionId) {
    if let Err(error) = agents.forget_tracked(execution_id).await {
        log!("unused overload recovery handoff not removed: {error:#}");
    }
}

/// Release the claim a resume of the agent of `execution_id` in its wrapper
/// took on its record, once that restore did not start.
pub async fn release_restore(agents: &Agents, execution_id: &ExecutionId) {
    if let Err(error) = agents.release_tracked(execution_id).await {
        log!("claim of a restore that did not start not released: {error:#}");
    }
}

/// How a stop, such as `shoal stop`, cancelled the restore.
async fn requested_cancel(agents: &Agents, execution_id: &ExecutionId) -> Cancel {
    Cancel::requested(agents.stop_request(execution_id).await)
}

/// Resolves once a reload disables overload recovery, so a waiting agent
/// finishes with its restore record instead of waiting for load to recover.
async fn recovery_disabled(agents: &Agents) {
    let mut config = agents.config.watch();
    if config
        .wait_for(|config| !config.machine.overload.recovery.enabled)
        .await
        .is_err()
    {
        std::future::pending::<()>().await;
    }
}

async fn prepare_resume(
    resumes: Resumes<'_>,
    grant: Grant,
    protection: &Protection,
) -> Result<Action> {
    if (resumes.agents)
        .done_cancels_restore(resumes.daemon, resumes.workspace_id, protection)
        .await?
    {
        return Ok(cancelled_as_done());
    }
    resumes.resume(Some(grant)).await
}

/// What resumes the stopped agent of `execution_id` in the space
/// `workspace_id`, which its wrapper runs under `runs_under`, restoring it
/// under another narrowing when `takes_narrowing`.
#[derive(Clone, Copy)]
struct Resumes<'a> {
    agents: &'a Agents,
    daemon: &'a dyn Daemon,
    execution_id: &'a ExecutionId,
    workspace_id: &'a SpaceId,
    runs_under: Option<PermissionsConfig>,
    takes_narrowing: bool,
    skills: Option<&'a SkillDirectory>,
}

impl Resumes<'_> {
    /// Resume the stopped agent with the workspace's ports, under the
    /// narrowing its saved record gives it, unless a stop cancelled its
    /// restore. `grant` is what admitted an automatic restore.
    async fn resume(self, grant: Option<Grant>) -> Result<Action> {
        let Self {
            agents,
            daemon,
            execution_id,
            workspace_id,
            skills,
            ..
        } = self;
        let ports = daemon.leases().reserved_ports(workspace_id).await?;
        let (narrowing, saved) = self.saved_narrowing().await?;
        let resumed = (agents.resume_agent_execution(daemon, execution_id, grant)).await;
        if saved.is_some() && !matches!(resumed, Ok(true)) {
            release_restore(agents, execution_id).await;
        }
        if !resumed? {
            return Ok(Action::Stop(requested_cancel(agents, execution_id).await));
        }
        (agents.install_resumed_skills(daemon, execution_id, workspace_id, skills)).await;
        if let Some(narrowing) = narrowing {
            agents.give_agent_narrowing(execution_id, narrowing).await;
        }
        Ok(Action::Resume(Resumed {
            ports,
            narrowing,
            saved,
        }))
    }

    /// The narrowing the agent's saved record gives it when that differs
    /// from the one it ran with, which only a wrapper that `takes_narrowing`
    /// restores it under, as an older one leaves it to a new wrapper, and
    /// the record as its restore reads it, which this claims until the
    /// agent starts. An agent that saved nothing restores from its launch.
    async fn saved_narrowing(self) -> Result<SavedNarrowing> {
        let (run, execution) = (self.agents.claims.run().clone(), self.execution_id.clone());
        self.agents.release_abandoned_claims().await;
        let claimed = (self.agents.store)
            .write(move |tx| {
                if crate::saved_agents::rows::of_execution(tx, &execution)?.is_none() {
                    return Ok(None);
                }
                crate::saved_agents::rows::claim(tx, &run, &execution).map(Some)
            })
            .await
            .context("claim the agent's saved record")?;
        let Some(entry) = claimed else {
            return Ok((None, None));
        };
        let recovery::SavedValue::Stopped(record) = entry.value else {
            return Ok((None, None));
        };
        let narrowing = (self.runs_under)
            .filter(|ran| *ran != record.narrowing)
            .map(|_| record.narrowing);
        if narrowing.is_some() && !self.takes_narrowing {
            release_restore(self.agents, self.execution_id).await;
            let space = self.agents.shown_space(self.workspace_id).await;
            anyhow::bail!(
                "the agent's wrapper runs an earlier Shoal, which cannot restore it under the permissions it was given since; shoal resume {space} restores it in a new one"
            );
        }
        let saved = record.into_last_session(entry.execution, Some(entry.saved_at));
        Ok((narrowing, Some(Box::new(saved))))
    }
}

/// What [`Resumes::saved_narrowing`] returns.
type SavedNarrowing = (
    Option<PermissionsConfig>,
    Option<Box<recovery::LastSession>>,
);

#[cfg(test)]
mod tests;
