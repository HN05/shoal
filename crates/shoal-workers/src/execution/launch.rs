//! A tracked execution from its daemon record to its reported completion: the
//! launch it prepares, the runs of its command, and what follows each run.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use std::{
    ffi::OsString,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};

use super::{
    Mode,
    completion::{End, report_completion},
    curve_reads::Measured,
    demo, input,
    link::Link,
    mode::OwnPushGate,
    pause::{AfterPause, Halt, Restores, pause_agent, record_stopped_command},
    recovery,
    spawn::AgentLaunch,
    supervise::{Outcome, Saving, supervise},
    takeover, wake,
};
use crate::{
    caller::Caller,
    client::connection::CommandPaths,
    config::permissions::Pushes,
    env,
    env::Environment,
    model::ExecutionPlan,
    paths::Paths,
    process::{self, identity::Identity},
    protocol::{Body, ExecutionMethod, Reattach, timing},
    sessions::Origin,
    workers::{Worker, internal_command},
};
use shoal_ids::{queue_entry_ids::QueueEntryId, report_ids::ReportId};
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::approvals::Undecided;
use shoal_protocol::byte_counts::ByteCount;
use shoal_protocol::protocol::ScopeMemory;
use shoal_protocol::runs::{RunEnd, RunReport};
use shoal_protocol::space_names::SpaceSelector;

/// A tracked execution the daemon recorded, with the command it runs next and
/// what that command receives.
pub(super) struct TrackedLaunch {
    link: Link,
    plan: ExecutionPlan,
    command: Vec<OsString>,
    auth: Option<AgentLaunch>,
    recovery: Option<recovery::Recovery>,
    /// The execution whose saved agent a restored agent takes once it is
    /// registered.
    restores: Option<ExecutionId>,
    /// The agent, as the execution registered it.
    agent: Option<super::TrackedAgent>,
    /// The command of the agent's launch, when that began a new session,
    /// which a restore runs again once the session it saved is gone.
    first_launch: Option<Vec<OsString>>,
    /// What the scopes of its runs recorded of their memory.
    memory: Option<ScopeMemory>,
    /// Whether this process ends the session it runs in, which the binary
    /// it hands over to does in its place.
    ends_session: bool,
    /// The daemon stopped the agent to continue it in the place it ran in.
    keeps_place: bool,
}

pub(super) async fn run_tracked(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    command: Vec<OsString>,
    mode: Mode,
    agent: Option<super::TrackedAgent>,
) -> Result<i32> {
    // A scoped process that runs an agent here runs its own space's agent,
    // which its starter's stops leave running.
    let _group = (agent.is_some() && caller.paths.is_scoped())
        .then(super::own_group::OwnGroup::lead)
        .transpose()?;
    let launch = prepare_tracked_launch(caller, workspace, command, &mode, agent).await?;
    launch.run_to_end(caller, &mode).await
}

/// The end of an admitted command's run that ended with `outcome` after
/// `took`, its scope or tree having recorded `measured`: finished only when
/// the command ended on its own.
fn ran(outcome: &Outcome, measured: Measured, took: Duration) -> RunReport {
    let memory = measured.memory.unwrap_or_default();
    RunReport::Ran {
        report: ReportId::generate(),
        peak: ByteCount(memory.peak),
        duration_ms: took.as_millis().try_into().unwrap_or(u64::MAX),
        end: if matches!(outcome, Outcome::Exited(_)) {
            RunEnd::Finished
        } else {
            RunEnd::Stopped
        },
        succeeded: matches!(outcome, Outcome::Exited(0)),
        oom_killed: memory.oom_kills > 0,
        curve: measured.curve,
    }
}

/// Restore the agent of a wrapper that continues from this binary.
pub(super) async fn run_taken_over(caller: Caller<'_>, taken: super::TakenOver) -> Result<i32> {
    let mode = match taken.log.clone() {
        Some(log) => Mode::Detached {
            log,
            job: false,
            jobserver: None,
            restores: Vec::new(),
            acp: None,
        },
        None => Mode::Command,
    };
    let launch = prepare_taken_over_launch(caller, taken, &mode).await?;
    launch.run_to_end(caller, &mode).await
}

impl TrackedLaunch {
    /// Run the command until the execution ends, then report its end.
    pub(super) async fn run_to_end(mut self, caller: Caller<'_>, mode: &Mode) -> Result<i32> {
        let wake = self.wake_session(mode, caller.env);
        let mut restarts = demo::Restarts::default();
        let result = loop {
            let started = Instant::now();
            let outcome = self.run(caller, mode, wake.clone()).await;
            if let Some(refusal) = self.link.refusal() {
                eprintln!("shoal: {refusal}; command stopped");
            }
            let ran = started.elapsed();
            // A failure after the run, such as a restored agent's proxy that
            // cannot start, still reports the execution's end; a restore record
            // it did not consume stays for `shoal resume`.
            let next = match outcome {
                Ok(outcome) => {
                    self.after_run(caller, mode, outcome, &mut restarts, ran)
                        .await
                }
                Err(error) => Err(error),
            };
            match next {
                Ok(Some(code)) => break Ok(code),
                Ok(None) => {}
                Err(error) => break Err(error),
            }
        };
        let result = roll_back_failed_merge(&self.plan, result).await;
        // Marked before the end is reported, which lets the rerun start.
        let marked = self.keeps_place && mode.in_callers_terminal() && mark_for_rerun(caller).await;
        let result = self.finish(mode, result).await;
        if marked && result.is_ok() {
            leave_for_rerun();
        }
        result
    }

    /// The terminal session to wake the agent in when it is idle.
    fn wake_session(&self, mode: &Mode, env: &Environment) -> Option<wake::Wake> {
        let integration = self.auth.as_ref().and_then(|auth| auth.integration);
        wake::session(integration, mode, env)
    }

    /// Report the keys the agent reads from its terminal while it runs.
    fn input(&self, caller: Caller<'_>) -> Option<input::Monitor> {
        let paths = caller.paths;
        let reads = self.auth.as_ref()?.reads_terminal;
        reads.then(|| input::start(paths, &self.plan))
    }

    /// Run the command once; a setup without a configured command has
    /// nothing to run.
    async fn run(
        &mut self,
        caller: Caller<'_>,
        mode: &Mode,
        wake: Option<wake::Wake>,
    ) -> Result<Outcome> {
        if mode.is_setup() && self.command.is_empty() {
            return Ok(Outcome::Exited(0));
        }
        if let Mode::Demo { launch } = mode {
            demo::announce(launch);
        }
        // Prompts only while this child runs, which reports its state.
        let _waker = wake.map(|wake| wake::start(caller, &self.plan, wake));
        let _input = self.input(caller);
        let plan = &self.plan;
        if let Some(admission) = mode.admission() {
            admission.runs_as(&plan.id);
        }
        let started = Instant::now();
        let (outcome, measured) = supervise(
            &mut self.link,
            caller,
            plan,
            &self.command,
            mode,
            self.auth.as_ref(),
            Saving {
                restored_from: self.restores.as_ref(),
            },
        )
        .await?;
        let memory = measured.memory;
        if let Some(admission) = mode.admission() {
            admission
                .end(ran(&outcome, measured, started.elapsed()))
                .await;
        }
        self.add_run_memory(memory);
        Ok(outcome)
    }

    /// Add what a run's scope recorded of its `memory` to the earlier runs'.
    fn add_run_memory(&mut self, memory: Option<ScopeMemory>) {
        self.memory = match (self.memory, memory) {
            (Some(earlier), Some(run)) => Some(earlier.and(run)),
            (earlier, run) => earlier.or(run),
        };
    }

    /// What follows a run, `ran` long, that ended with `outcome`: the exit
    /// code to finish with, or `None` to run the command again.
    async fn after_run(
        &mut self,
        caller: Caller<'_>,
        mode: &Mode,
        outcome: Outcome,
        restarts: &mut demo::Restarts,
        ran: Duration,
    ) -> Result<Option<i32>> {
        match outcome {
            Outcome::Exited(code) | Outcome::Killed(code) | Outcome::Interrupted(code)
                if matches!(mode, Mode::Demo { .. }) =>
            {
                self.restart_demo(code, restarts.after(ran)).await
            }
            // An agent killed from outside, as by the OOM killer, did not
            // choose to quit, so it sleeps as one a signal ended does.
            Outcome::Killed(code) if self.recovery.is_some() => {
                let restored = self.resolve_pause(caller, mode, &Halt::killed()).await?;
                Ok((!restored).then_some(code))
            }
            Outcome::Exited(code) | Outcome::Killed(code) | Outcome::Interrupted(code) => {
                Ok(Some(code))
            }
            Outcome::Stopped {
                code,
                cause,
                keep_place,
            } => {
                self.report_stopped(&cause);
                self.keeps_place = keep_place;
                Ok(Some(code))
            }
            // Only an agent's session is saved when its own session ends.
            Outcome::Paused {
                code,
                stop: Halt::Ended { .. },
            } if self.recovery.is_none() => Ok(Some(code)),
            Outcome::Paused { code, stop } => {
                self.keeps_place = stop.keeps_place();
                let restored = self.resolve_pause(caller, mode, &stop).await?;
                Ok((!restored).then_some(code))
            }
        }
    }

    /// Tell the user the daemon stopped the agent or command for `cause`.
    fn report_stopped(&self, cause: &EndCause) {
        let stopped = if self.recovery.is_some() {
            "agent"
        } else {
            "command"
        };
        eprintln!("shoal: {stopped} stopped: {cause}");
    }

    /// Wait `delay` before the demo's next run: `None` to run it again, or
    /// the exited run's `code` once the demo stopped.
    async fn restart_demo(&mut self, code: i32, delay: Duration) -> Result<Option<i32>> {
        eprintln!(
            "shoal: demo exited with status {code}; restarting in {}s",
            delay.as_secs()
        );
        let Some(reason) = demo::next_run(&mut self.link, delay).await? else {
            return Ok(None);
        };
        eprintln!("shoal: demo stopped: {reason}");
        Ok(Some(code))
    }

    /// Pause the agent, or keep a stopped command for `shoal resume`; true
    /// when the daemon restored the agent to run again.
    async fn resolve_pause(
        &mut self,
        caller: Caller<'_>,
        mode: &Mode,
        stop: &Halt,
    ) -> Result<bool> {
        let paths = caller.paths;
        let Some(recovery) = &self.recovery else {
            if mode.records_stopped_command() {
                record_stopped_command(&mut self.link, &self.plan, &self.command, stop).await;
            }
            return Ok(false);
        };
        // The pause reports its run's memory; a restored run reports its own.
        let memory = self.memory.take();
        let restores = Restores {
            recovery,
            first_launch: self.first_launch.as_deref(),
        };
        match pause_agent(&mut self.link, caller, &self.plan, restores, stop, memory).await? {
            AfterPause::Finish => Ok(false),
            AfterPause::Moved => {
                self.keeps_place = true;
                Ok(false)
            }
            AfterPause::TakeOver {
                installed,
                saved,
                narrowing,
            } => {
                // The installed binary prepares the agent's launch again
                // from what this wrapper hands it.
                if let Some(narrowing) = narrowing {
                    self.keep_narrowing(narrowing);
                }
                Err(self
                    .hand_over(caller, mode, &installed, saved.as_deref())
                    .await)
            }
            AfterPause::Restart {
                command,
                proxy,
                ports,
                restores,
                narrowing,
            } => {
                if let Some(narrowing) = narrowing {
                    self.give_narrowing(caller, narrowing).await?;
                }
                // The restore command may name another proxy, or none, or
                // send its requests elsewhere; what the old one reported goes
                // with it.
                let (directory, environment) = (&self.plan.space.path, &self.plan.environment);
                if let Some(auth) = self.auth.as_mut()
                    && auth
                        .restart_proxy(proxy, &command, directory, environment)
                        .await?
                {
                    let (workspace, execution) = (&self.plan.space.id, &self.plan.id);
                    crate::proxy::forget_reports(paths, workspace, execution).await;
                    auth.report_proxy(paths, workspace, execution);
                }
                self.plan.ports = ports;
                self.command = command;
                self.restores = restores;
                Ok(true)
            }
        }
    }

    /// Restore the agent under `narrowing`, which the daemon resumed it
    /// under, as a new wrapper would start it: its pushes go through the
    /// gate its `push` permission asks for now.
    async fn give_narrowing(
        &mut self,
        caller: Caller<'_>,
        narrowing: crate::config::permissions::PermissionsConfig,
    ) -> Result<()> {
        let paths = caller.paths;
        self.keep_narrowing(narrowing);
        let (Some(auth), Some(agent)) = (self.auth.as_mut(), &self.agent) else {
            return Ok(());
        };
        let space = SpaceSelector::id(&self.plan.space.id);
        auth.regate(prepare_push_gate(paths, &space, Some(agent)).await?);
        Ok(())
    }

    /// Keep `narrowing` as the agent's, which its later recovery records
    /// and reattachments name.
    fn keep_narrowing(&mut self, narrowing: crate::config::permissions::PermissionsConfig) {
        if let Some(agent) = &mut self.agent {
            agent.narrowing = narrowing;
        }
        if let Some(recovery) = &mut self.recovery {
            recovery.narrowing = narrowing;
        }
        self.link.keep_narrowing(narrowing);
    }

    /// Continue from `installed`, which restores the agent as the daemon
    /// `saved` it. The agent's proxy and secrets go first, since this
    /// process never exits to release them. Returns only on failure.
    async fn hand_over(
        &mut self,
        caller: Caller<'_>,
        mode: &Mode,
        installed: &Path,
        saved: Option<&shoal_protocol::executions::LastSession>,
    ) -> anyhow::Error {
        let paths = caller.paths;
        let Some(agent) = self.agent.clone() else {
            return anyhow::anyhow!("only an agent's wrapper continues from the installed shoal");
        };
        let proxied = self.auth.take().is_some_and(|auth| auth.proxy.is_some());
        let (workspace, execution) = (&self.plan.space.id, &self.plan.id);
        // What the stopped proxy reported goes with it.
        if proxied {
            crate::proxy::forget_reports(paths, workspace, execution).await;
        }
        let handover = takeover::Handover {
            workspace,
            agent: &agent,
            saved,
            first_launch: self.first_launch.as_deref(),
            ends_session: self.ends_session,
        };
        takeover::exec(paths, installed, &self.link, mode, handover)
    }

    /// Report the result, the command's exit code or the wrapper's failure,
    /// unless the daemon refused the execution; setup fails when the report
    /// does.
    async fn finish(mut self, mode: &Mode, result: Result<i32>) -> Result<i32> {
        if self.link.refusal().is_some() {
            return result;
        }
        // Report only after child/process-group cleanup. A lost connection never
        // grants the daemon permission to assume processes stopped.
        let end = End::of(&result);
        let report = report_completion(&mut self.link, end, self.memory, mode).await;
        if let Some(admission) = mode.admission() {
            admission.completed(matches!(report, Ok(true)));
        }
        if mode.is_setup() {
            report?;
        } else if let Err(error) = report {
            eprintln!("warning: unable to report execution completion: {error:#}");
        }
        result
    }
}

/// Mark the place this wrapper runs in for the rerun of its agent, which
/// continues there; whether it did. A place left unmarked ends with this
/// process, and the agent restarts in another.
async fn mark_for_rerun(caller: Caller<'_>) -> bool {
    crate::terminal::mark_place_for_rerun(&caller.paths.state, caller.env)
        .await
        .unwrap_or_else(|error| {
            eprintln!("warning: the agent restarts in another place: {error:#}");
            false
        })
}

/// Become the shell the marked place keeps for the agent's rerun. Returns
/// only when that fails, which ends the place with this process.
fn leave_for_rerun() {
    let error = crate::terminal::leave_shell_for_rerun();
    eprintln!("warning: the agent restarts in another place: {error:#}");
}

/// Undo the merge or unmerge of a command that failed; a failed rollback
/// replaces the result.
async fn roll_back_failed_merge(plan: &ExecutionPlan, result: Result<i32>) -> Result<i32> {
    if matches!(result, Ok(0)) {
        return result;
    }
    if let Some(merge) = &plan.merge {
        crate::git::merge::rollback_merge(merge).await?;
    }
    if let Some(unmerge) = &plan.unmerge {
        crate::git::unmerge::rollback_unmerge(unmerge).await?;
    }
    result
}

pub(super) async fn prepare_tracked_launch(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    command: Vec<OsString>,
    mode: &Mode,
    agent: Option<super::TrackedAgent>,
) -> Result<TrackedLaunch> {
    // An agent's proxy reports through the installed binary after an
    // upgrade, so the binary is read now, before the upgrade can replace it.
    if agent.is_some() {
        crate::installed::remember_started();
    }
    let paths = caller.paths;
    let place = terminal_place(caller, mode).await;
    let mut auth = prepare_agent_launch(caller, &workspace, mode, agent.as_ref()).await?;
    let recovery = if let Some(agent) = &agent {
        Some(launch_recovery(caller, &workspace, mode, agent).await)
    } else {
        None
    };
    let recover = recovery.as_ref().is_some_and(|recovery| recovery.automatic);
    let queue_entry = caller
        .launch
        .queue_entry
        .clone()
        .filter(|_| agent.is_some());
    let (mut link, plan) = open_execution(
        paths,
        workspace,
        mode,
        (agent.as_ref(), queue_entry),
        recover,
        place,
    )
    .await?;
    if agent.is_some() {
        super::containers::start_for_agent(paths, &plan).await;
    }
    // The daemon has registered the execution, so a launch that fails from
    // here reports its end, which lets the daemon forget it.
    let command = match ready_command(paths, &plan, command, mode, auth.as_mut()).await {
        Ok(command) => command,
        Err(error) => return Err(fail_launch(&mut link, mode, error).await),
    };
    let first_launch = (agent.as_ref())
        .is_some_and(|agent| agent.new_session)
        .then(|| command.clone());
    Ok(TrackedLaunch {
        link,
        plan,
        command,
        auth,
        recovery,
        restores: None,
        agent,
        first_launch,
        memory: None,
        ends_session: caller.launch.ends_session,
        keeps_place: false,
    })
}

/// The launch of a wrapper that continues from this binary: it registers
/// again over the connection it was handed, then restores its agent from the
/// record.
async fn prepare_taken_over_launch(
    caller: Caller<'_>,
    taken: super::TakenOver,
    mode: &Mode,
) -> Result<TrackedLaunch> {
    let paths = caller.paths;
    crate::installed::remember_started();
    let super::TakenOver {
        workspace,
        agent,
        connection,
        saved,
        first_launch,
        ..
    } = taken;
    let mut link = takeover::connection(connection)?;
    let registered = async {
        let (place, auth, recovery) = prepare_restore(caller, &workspace, &agent, mode).await?;
        let plan = takeover::register_again(&mut link, place).await?;
        anyhow::Ok((auth, recovery, plan, this_wrapper()?))
    }
    .await;
    let (mut auth, recovery, plan, wrapper) = match registered {
        Ok(registered) => registered,
        Err(error) => return Err(fail_launch(&mut link, mode, error).await),
    };
    allow_reattach(
        &mut link,
        paths,
        &plan,
        wrapper,
        Some(&agent),
        recovery.automatic,
    );
    let restoring = super::restore::Restoring {
        recovery: &recovery,
        plan: &plan,
        saved: saved.as_ref(),
        first_launch: first_launch.as_deref(),
    };
    let (command, proxy) = super::restore::restore_command(restoring, caller).await;
    // The restore command was resolved to go through `proxy`, from the same
    // settings.
    if let Some(auth) = auth.as_mut() {
        auth.routed = proxy;
    }
    let command = match ready_command(paths, &plan, command, mode, auth.as_mut()).await {
        Ok(command) => command,
        Err(error) => return Err(fail_launch(&mut link, mode, error).await),
    };
    Ok(TrackedLaunch {
        link,
        plan,
        command,
        auth,
        recovery: Some(recovery),
        restores: saved.map(|saved| saved.execution),
        agent: Some(agent),
        first_launch,
        memory: None,
        ends_session: caller.launch.ends_session,
        keeps_place: false,
    })
}

/// How `agent`, launched in `workspace` by `mode`, recovers. The wrapper
/// restores no session it serves as an ACP client.
async fn launch_recovery(
    caller: Caller<'_>,
    workspace: &SpaceSelector,
    mode: &Mode,
    agent: &super::TrackedAgent,
) -> recovery::Recovery {
    match mode.acp() {
        Some(_) => super::restore::unrecoverable(agent),
        None => super::restore::for_launch(caller, workspace, agent).await,
    }
}

/// Prepare the agent of `workspace` that a taken-over wrapper restores, with
/// the place it runs in, within [`takeover::PREPARATION_LIMIT`].
async fn prepare_restore(
    caller: Caller<'_>,
    workspace: &SpaceId,
    agent: &super::TrackedAgent,
    mode: &Mode,
) -> Result<(Option<Origin>, Option<AgentLaunch>, recovery::Recovery)> {
    let workspace = &SpaceSelector::id(workspace);
    takeover::within_preparation_limit(async {
        let place = terminal_place(caller, mode).await;
        let auth = prepare_agent_launch(caller, workspace, mode, Some(agent)).await?;
        let recovery = super::restore::for_launch(caller, workspace, agent).await;
        takeover::ensure_restorable(&recovery)?;
        Ok((place, auth, recovery))
    })
    .await
}

/// Report the end of a registered execution whose launch failed with `error`,
/// which lets the daemon forget it, and return the error.
async fn fail_launch(link: &mut Link, mode: &Mode, error: anyhow::Error) -> anyhow::Error {
    if let Err(report) = report_completion(link, End::failed(&error), None, mode).await {
        eprintln!("warning: unable to report execution completion: {report:#}");
    }
    error
}

/// Where the wrapper runs in a terminal host, Shoal's own when it opened
/// that place for this process. A detached command or a demo never runs in
/// the caller's terminal.
async fn terminal_place(caller: Caller<'_>, mode: &Mode) -> Option<Origin> {
    if !mode.in_callers_terminal() {
        return None;
    }
    (crate::terminal::current_place(caller.env).await).map(|place| Origin {
        owned: place.owned || caller.launch.opened_chat_place,
        ..place
    })
}

/// Start the agent's proxy for the registered `plan`, and the command it
/// runs.
async fn ready_command(
    paths: &CommandPaths,
    plan: &ExecutionPlan,
    command: Vec<OsString>,
    mode: &Mode,
    auth: Option<&mut AgentLaunch>,
) -> Result<Vec<OsString>> {
    if let Some(auth) = auth {
        auth.start_proxy(&command, &plan.space.path, &plan.environment)
            .await?;
        auth.report_proxy(paths, &plan.space.id, &plan.id);
    }
    execution_command(paths, plan, command, mode)
}

/// `agent` takes the slot of its queue entry, when it has one.
async fn open_execution(
    paths: &CommandPaths,
    workspace: SpaceSelector,
    mode: &Mode,
    (agent, queue_entry): (Option<&super::TrackedAgent>, Option<QueueEntryId>),
    recover: bool,
    place: Option<Origin>,
) -> Result<(Link, ExecutionPlan)> {
    let wrapper = this_wrapper()?;
    let method = ExecutionMethod::Execute {
        space: workspace,
        worktree: mode.worktree().cloned(),
        wrapper: wrapper.clone(),
        kind: mode.kind(),
        queue_entry,
        agent: agent.map(|agent| agent.name.clone()),
        model: agent.map(|agent| agent.model.clone()).unwrap_or_default(),
        mode: agent.map(|agent| agent.mode.clone()),
        narrowing: agent.map(|agent| agent.narrowing).unwrap_or_default(),
        new_session: agent.is_some_and(|agent| agent.new_session),
        recover,
        reattach: mode.reattaches(),
        demo: match mode {
            Mode::Demo { launch } => Some(launch.clone()),
            _ => None,
        },
        origin: place.map(Box::new),
        source: mode.source(),
        job: mode.runs_job(),
        jobserver: mode.job_jobserver().is_some(),
        shoal_run: mode.shoal_run(),
        publish: mode.publishes(),
        merge: match mode {
            Mode::Merge { options, .. } => Some(Box::new(options.clone())),
            _ => None,
        },
    };
    let kind = mode.kind();
    let (mut link, body) = Link::open(paths, method, timing::execution_start_timeout(kind)).await?;
    let plan = match body {
        Body::ApprovalRequest(request) => {
            return Err(Undecided(request).into());
        }
        body => ExecutionPlan::try_from(body)?,
    };
    if mode.reattaches() {
        allow_reattach(&mut link, paths, &plan, wrapper, agent, recover);
    }
    Ok((link, plan))
}

/// This process, as the daemon records an execution's wrapper.
fn this_wrapper() -> Result<Identity> {
    process::identity::capture(std::process::id())?.context("cannot identify execution wrapper")
}

/// Let the execution of `plan`, which `wrapper` runs, reattach to the next
/// daemon once its command runs.
fn allow_reattach(
    link: &mut Link,
    paths: &Paths,
    plan: &ExecutionPlan,
    wrapper: Identity,
    agent: Option<&super::TrackedAgent>,
    recover: bool,
) {
    link.allow_reattach(
        paths,
        Reattach {
            execution: plan.id.clone(),
            wrapper,
            child: None,
            group_id: 0,
            scope_token: plan.scope_token.clone(),
            agent: agent.map(|agent| agent.name.clone()),
            model: agent.map(|agent| agent.model.clone()).unwrap_or_default(),
            mode: agent.map(|agent| agent.mode.clone()),
            narrowing: agent.map(|agent| agent.narrowing).unwrap_or_default(),
            recover,
            running_ms: 0,
            awaiting_restore: None,
            between_runs: false,
            reports_status: false,
            space_number: Some(plan.space.number),
        },
    );
}

async fn prepare_agent_launch(
    caller: Caller<'_>,
    workspace: &SpaceSelector,
    mode: &Mode,
    agent: Option<&super::TrackedAgent>,
) -> Result<Option<AgentLaunch>> {
    let paths = caller.paths;
    let has_agent = agent.is_some();
    if !has_agent && gates_own_pushes(mode, caller.env) {
        return gated_launch(caller, workspace).await.map(Some);
    }
    if !has_agent && !matches!(mode, Mode::Publish) {
        return Ok(None);
    }
    let (config, settings) = crate::settings::configuration(
        paths,
        crate::protocol::ConfigTarget::Space(workspace.clone()),
    )
    .await?;
    let daemon = super::spawn::KeyDaemon {
        paths: paths.clone(),
        space: workspace.clone(),
    };
    let secrets = if has_agent {
        let secrets = &settings.agent_secrets;
        let elsewhere = crate::secrets::environment_elsewhere(paths, workspace, secrets).await?;
        shoal_core::secrets::Launch::prepare(secrets, elsewhere, (paths, caller.env)).await?
    } else {
        Default::default()
    };
    // An agent Shoal cannot point at its proxy does not start.
    let routed = match agent {
        Some(agent) => crate::agents::launch_proxy(&settings, &agent.name)?.cloned(),
        None => None,
    };
    let fetched_key = super::spawn::fetch_command_key(routed.as_ref(), Some(&daemon)).await?;
    let push_gate = match agent {
        Some(agent) => prepare_push_gate(paths, workspace, Some(agent)).await?,
        None => Default::default(),
    };
    let mut git = super::agent_git::Launch::prepare(
        settings.agents.git_profile.as_deref(),
        &config.machine.git_profiles,
    )?;
    git.add_agent_logins(paths, config.machine.forges.agent_token_hosts())?;
    Ok(Some(AgentLaunch {
        git,
        push_gate,
        secrets,
        output: has_agent.then(|| env::agent_output(caller.env)).flatten(),
        python: has_agent.then(|| paths.state.clone()),
        integration: agent.map(|agent| settings.integration(&agent.name)),
        environment: agent
            .map(|agent| settings.launch(&agent.name).environment_with(&agent.model))
            .unwrap_or_default(),
        home: paths.home.clone(),
        inherited: caller.env.clone(),
        routed,
        fetched_key,
        daemon: Some(daemon),
        proxy: None,
        reads_terminal: has_agent && input::has_terminal(),
    }))
}

/// Whether a launch without an agent, started with `inherited`, holds its
/// child's pushes to its workspace's own `push` permission, as its mode's
/// [`OwnPushGate`] says.
fn gates_own_pushes(mode: &Mode, inherited: &Environment) -> bool {
    match mode.own_push_gate() {
        OwnPushGate::Always => true,
        OwnPushGate::WhenScoped => inherited.is_set(env::SCOPE_TOKEN),
        OwnPushGate::Never => false,
    }
}

/// What the child of a launch without an agent that
/// [`gates_own_pushes`] receives: only the push gate of its workspace's own
/// `push` permission, which the system space above a CI job holds at
/// `deny`. It gets no agent's Git profile, logins or secrets.
async fn gated_launch(caller: Caller<'_>, workspace: &SpaceSelector) -> Result<AgentLaunch> {
    Ok(AgentLaunch {
        git: Default::default(),
        push_gate: prepare_push_gate(caller.paths, workspace, None).await?,
        secrets: Default::default(),
        output: None,
        python: None,
        integration: None,
        environment: Default::default(),
        home: caller.paths.home.clone(),
        inherited: caller.env.clone(),
        routed: None,
        fetched_key: None,
        daemon: None,
        proxy: None,
        reads_terminal: false,
    })
}

/// The helper that holds back the pushes of `agent`, or of a launch
/// without one, to the remotes of the repository of the workspace `space`
/// names, for approval, or refuses them. The `push` permission at launch
/// decides: the agent's, with its mode and narrowing, else the
/// workspace's own. None where it pushes directly, or in a chat, which has
/// no branch of its own for push approvals to bind.
async fn prepare_push_gate(
    paths: &CommandPaths,
    space: &SpaceSelector,
    agent: Option<&shoal_protocol::executions::TrackedAgent>,
) -> Result<super::agent_git::push_gate::Launch> {
    let records = crate::homes::records(paths, space).await?;
    let crate::agents::AgentHome::Workspace(workspace) = records.home()? else {
        return Ok(Default::default());
    };
    let workspace = &SpaceSelector::id(&workspace.id);
    let mode = agent.map(|agent| agent.mode.clone());
    let narrowing = agent.map(|agent| agent.narrowing).unwrap_or_default();
    let permissions =
        crate::client::permissions::launch_permissions(paths, workspace.clone(), mode, narrowing)
            .await?;
    if permissions.push.value == Pushes::Direct {
        return Ok(Default::default());
    }
    let workspace = crate::client::workspaces::verify(paths, workspace.clone(), false).await?;
    super::agent_git::push_gate::Launch::prepare(paths, &workspace.path)
        .await
        .context("the push permission")
}

fn execution_command(
    paths: &Paths,
    plan: &ExecutionPlan,
    command: Vec<OsString>,
    mode: &Mode,
) -> Result<Vec<OsString>> {
    if let Some(merge) = &plan.merge {
        let Mode::Merge { result, .. } = mode else {
            anyhow::bail!("only a merge execution merges");
        };
        return internal_command(
            paths,
            false,
            Worker::Merge {
                plan: &serde_json::to_string(merge)?,
                result,
            },
        );
    }
    if let Some(unmerge) = &plan.unmerge {
        let Mode::Unmerge { result } = mode else {
            anyhow::bail!("only an unmerge execution unmerges");
        };
        return internal_command(
            paths,
            false,
            Worker::Unmerge {
                plan: &serde_json::to_string(unmerge)?,
                result,
            },
        );
    }
    if let Some(copy) = &plan.copy_ignored {
        return internal_command(
            paths,
            false,
            Worker::CopyIgnored {
                exclude: &copy.exclude,
                setup_cmd: plan.setup_cmd.as_deref(),
            },
        );
    }
    Ok(match &plan.setup_cmd {
        Some(path) => vec![path.as_os_str().to_owned()],
        None => command,
    })
}

#[cfg(test)]
mod tests;
