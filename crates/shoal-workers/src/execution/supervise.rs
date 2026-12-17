//! Supervising a tracked command until it exits or is stopped.
use shoal_ids::execution_ids::ExecutionId;
use std::{ffi::OsString, os::unix::process::ExitStatusExt, process::ExitStatus};

use anyhow::{Context, Result, bail, ensure};
use rustix::process::{Pid, Signal};
use tokio::{
    process::Child,
    signal::unix::{self as unix_signal, SignalKind, signal},
    sync::watch,
    time::timeout,
};

use super::{
    Mode, acp,
    admission::{self, Admission},
    curve_reads::{CurveReads, Measured},
    job_tokens::{self, JobTokens},
    link::{Link, Received, Refused},
    pause::Halt,
    program_status::Reporter,
    scope_memory,
    signal_report::SignalReport,
    spawn::{AgentLaunch, spawn},
    tree_memory,
};
use crate::{
    caller::Caller,
    env::Environment,
    model::ExecutionPlan,
    paths::Paths,
    process,
    protocol::{Control, ExecutionEvent, timing},
};
use shoal_core::execution::{DetachedLaunch, Terminal, exit_code, report_launch};
use shoal_protocol::agent_ends::{EndCause, SignalTarget};
use shoal_protocol::executions::Tier;
use shoal_protocol::usage::Account;

#[derive(Debug)]
pub(super) enum Outcome {
    Exited(i32),
    /// The command died of SIGKILL, which neither this wrapper nor the
    /// daemon sent, as the OOM killer sends it.
    Killed(i32),
    /// The wrapper stopped the command, as an interrupt, a cancellation or
    /// protection's stop of an admitted command has it do.
    Interrupted(i32),
    /// The daemon stopped the command without saving it, keeping its place
    /// for the agent's rerun when `keep_place`.
    Stopped {
        code: i32,
        cause: EndCause,
        keep_place: bool,
    },
    Paused {
        code: i32,
        stop: Halt,
    },
}

impl Outcome {
    /// The code the command ended with.
    pub(super) fn code(&self) -> i32 {
        match self {
            Self::Exited(code)
            | Self::Killed(code)
            | Self::Interrupted(code)
            | Self::Stopped { code, .. }
            | Self::Paused { code, .. } => *code,
        }
    }

    /// A command that ended by itself or by a signal, paused when `halt`
    /// names the end of the session it ran in, and interrupted by any other
    /// signal, such as one its terminal sent its process group.
    fn ended(status: ExitStatus, halt: Option<Halt>) -> Self {
        let code = exit_code(status);
        match (halt, status.signal()) {
            (Some(stop), _) => Self::Paused { code, stop },
            (None, Some(signal)) if signal == Signal::KILL.as_raw() => Self::Killed(code),
            (None, Some(_)) => Self::Interrupted(code),
            (None, None) => Self::Exited(code),
        }
    }

    /// A command stopped with `code` because the daemon sent `control`,
    /// refused its reattachment or went away.
    fn stopped_by(control: Result<Control>, code: i32) -> Result<Self> {
        Ok(match control {
            Ok(Control::OverloadStop { protection, .. }) => Self::Paused {
                code,
                stop: Halt::Protection { protection },
            },
            Ok(Control::Pause {
                cause,
                shutdown: true,
                ..
            }) => Self::Paused {
                code,
                stop: Halt::Shutdown { cause },
            },
            Ok(Control::Pause {
                cause,
                removed,
                keep_place,
                ..
            }) => Self::Paused {
                code,
                stop: Halt::Pause {
                    cause,
                    removed,
                    keep_place,
                },
            },
            // A refused reattachment saves the session as a stop does.
            Err(error) if error.is::<Refused>() => Self::Paused {
                code,
                stop: Halt::Pause {
                    cause: EndCause::Refused {
                        error: error.to_string(),
                    },
                    removed: false,
                    keep_place: false,
                },
            },
            Ok(Control::Stop {
                cause: Some(cause),
                keep_place,
                ..
            }) => Self::Stopped {
                code,
                cause,
                keep_place,
            },
            Ok(Control::Stop { cause: None, .. }) => Self::Exited(code),
            Ok(_) => bail!("unexpected execution control"),
            Err(error) => {
                return Err(error.context(
                    "daemon disconnected; command stopped, execution requires reconciliation",
                ));
            }
        })
    }
}

/// How a supervised command is restored from a saved agent.
pub(super) struct Saving<'a> {
    /// The execution whose saved agent a restored agent takes once it is
    /// registered.
    pub(crate) restored_from: Option<&'a ExecutionId>,
}

/// Launch the command, register its process group, and wait for it to exit
/// or for a stop request. Returns what the reads of its memory and CPU
/// recorded.
pub(super) async fn supervise(
    link: &mut Link,
    caller: Caller<'_>,
    plan: &ExecutionPlan,
    command: &[OsString],
    mode: &Mode,
    auth: Option<&AgentLaunch>,
    saving: Saving<'_>,
) -> Result<(Outcome, Measured)> {
    let paths: &Paths = caller.paths;
    let signals = ExecutionSignals::new(mode)?;
    let launcher = launcher(plan.tier, caller.env).await;
    let launcher = &limited(launcher, mode)[..];
    // Before the launch, so a kill before its scope is found still shows.
    let baseline = (!launcher.is_empty()).then(scope_memory::Baseline::read);
    // Before the launch too, so what the command boots counts as its own.
    let outside = memory_outside(mode);
    let account = auth.and_then(|launch| launch.usage_account(command, plan));
    let launching = (command, launcher);
    let (mut child, group, terminal, _scope) = spawn_registered_child(
        (paths, caller.env),
        plan,
        launching,
        mode,
        auth,
        link.status(),
    )?;
    let watch = MemoryWatch::start(baseline, mode, group.pid(), terminal.is_some(), outside);
    register_child(link, plan, mode, &group, saving.restored_from, account).await?;
    let client = serve_acp_agent(caller, plan, mode, &mut child)?;
    let mut running = Running {
        child: &mut child,
        group: &group,
        client: client.as_ref(),
    };
    let report = SignalReport { paths, plan };
    let tokens = JobTokens::of(mode);
    let outcome = wait_for_child(link, &mut running, (signals, tokens), report).await?;
    if let (Outcome::Exited(_), Some(admission)) = (&outcome, mode.admission()) {
        admission.exited();
    }
    if let Outcome::Exited(code) | Outcome::Interrupted(code) = outcome {
        link.status().agent_exited(code).await;
    }
    // A command owns its process group; descendants do not outlive its lease.
    drop(group);
    let measured = (watch.map(|watch| watch.finish(outcome.code()))).unwrap_or_default();
    Ok((outcome, measured))
}

/// What reads a running command's memory: the scope it runs in, or for an
/// admitted command without one its process tree.
enum MemoryWatch {
    Scope(scope_memory::Watch),
    /// An admitted command's tree, which stops where higher-ranked work
    /// would pause it, as only a scope freezes, with what stops it so.
    Tree(tree_memory::Watch, tokio::task::JoinHandle<()>),
}

impl MemoryWatch {
    /// Read the memory of the command `pid` of `mode`, in the scope
    /// `baseline` was read for when it has one, telling its admission what
    /// it holds. A tree's reads add what its build tools cause `outside`
    /// it. A command in a terminal's `foreground` stops rather than pause:
    /// frozen, it takes no interrupt the terminal sends.
    fn start(
        baseline: Option<scope_memory::Baseline>,
        mode: &Mode,
        pid: u32,
        foreground: bool,
        outside: tree_memory::Outside,
    ) -> Option<Self> {
        let admission = mode.admission();
        let using = admission.map(|admission| admission.usage());
        let pausing = admission.map(|admission| admission.pausing().stopping_only(foreground));
        let swapped = admission.map(|admission| admission.swap_usage());
        let curve = CurveReads::following(
            admission.map(Admission::concurrent).unwrap_or_default(),
            admission.map(Admission::read_reports),
        );
        match (baseline, using, pausing, swapped) {
            (Some(baseline), using, pausing, _) => {
                Some(Self::Scope(baseline.watch(pid, using, pausing, curve)))
            }
            (None, Some(using), Some(pausing), Some(swapped)) => Some(Self::Tree(
                tree_memory::Watch::start(pid, (using, swapped), (curve, outside)),
                tokio::spawn(stop_for_pauses(pausing)),
            )),
            (None, ..) => None,
        }
    }

    /// What the reads recorded once the command ended with `code`.
    fn finish(self, code: i32) -> Measured {
        match self {
            Self::Scope(watch) => watch.finish(code),
            Self::Tree(watch, pauses) => {
                pauses.abort();
                watch.finish()
            }
        }
    }
}

/// `launcher` with the CPU quota an admitted command in `mode` takes.
fn limited(launcher: &[OsString], mode: &Mode) -> Vec<OsString> {
    let quota = mode.admission().and_then(Admission::cpu_quota);
    match quota {
        Some(cores) => shoal_core::service::work::launch::with_cpu_quota(launcher, cores),
        None => launcher.to_vec(),
    }
}

/// What the build tools of an admitted command in `mode` cause outside its
/// tree, with or without the jobs granted at its start. Only macOS's
/// simulators do, where no command runs in a scope.
fn memory_outside(mode: &Mode) -> tree_memory::Outside {
    let tools = mode.admission().map_or(&[][..], Admission::tools);
    shoal_core::build_tools::memory_outside(tools)
}

/// Stop the command `pausing` follows whenever higher-ranked work would
/// pause it.
async fn stop_for_pauses(mut pausing: admission::Pausing) {
    loop {
        if let Some(asked) = pausing.changed().await {
            pausing.stop_instead(asked, None);
        }
    }
}

/// The command a child of `tier` starts through: its tier's slice, where a
/// scope can start, but a command inside an admitted one, as `env`, which
/// the wrapper inherited, says, stays in that command's scope, whose reads
/// count it.
async fn launcher(tier: Tier, env: &Environment) -> &'static [OsString] {
    match env.is_set(crate::env::ADMITTED_RUN) {
        true => &[],
        false => shoal_core::service::work::launch::launcher(tier, env).await,
    }
}

/// Register the process group of the child `mode` started with the daemon.
async fn register_child(
    link: &mut Link,
    plan: &ExecutionPlan,
    mode: &Mode,
    group: &ProcessGroup,
    resumed: Option<&ExecutionId>,
    account: Option<Account>,
) -> Result<()> {
    let restores = restored_executions(mode, resumed);
    let restored = matches!(mode, Mode::Recovery { .. }) || !restores.is_empty();
    register_process(link, group, restored, restores, account).await?;
    report_detached_launch(plan, mode, group)
}

/// Spawn a child as the terminal's foreground job.
fn spawn_registered_child(
    (paths, env): (&Paths, &Environment),
    plan: &ExecutionPlan,
    (command, launcher): (&[OsString], &[OsString]),
    mode: &Mode,
    auth: Option<&AgentLaunch>,
    status: &Reporter,
) -> Result<(
    Child,
    ProcessGroup,
    Option<Terminal>,
    process::scoped::Records,
)> {
    // Capture before spawning, and restore after child/process-group cleanup,
    // including failures before the terminal handoff.
    let mut terminal = Terminal::capture(true, env)?;
    // An agent's terminal is asked again for each child; a launch without
    // one, or with one that takes no escape sequences, reports nothing.
    if terminal.as_ref().is_some_and(Terminal::takes_escapes)
        && auth.is_some_and(|auth| auth.reads_terminal)
    {
        status.query();
    }
    // Descendants that clear their scope token find the wrapper's record from
    // their first instruction, and the child's once the wrapper is gone.
    let mut scope = process::scoped::Records::wrapper(&paths.state)?;
    let child = spawn(
        (paths, env),
        plan,
        command,
        mode,
        auth,
        terminal.as_ref(),
        launcher,
    )?;
    let pid = child.id().and_then(|pid| Pid::from_raw(pid.cast_signed()));
    let group = ProcessGroup(pid.context("child PID unavailable")?);
    scope.command(group.pid())?;
    handoff_terminal(&mut terminal, &group)?;
    Ok((child, group, terminal, scope))
}

async fn register_process(
    link: &mut Link,
    group: &ProcessGroup,
    restored: bool,
    restored_from: Vec<ExecutionId>,
    account: Option<Account>,
) -> Result<()> {
    let identity = process::identity::capture(group.pid())?;
    link.send(&ExecutionEvent::Started {
        account,
        child: identity.clone(),
        group_id: group.pid(),
        restored,
        restored_from,
        reports_status: link.status().reports(),
    })
    .await?;
    let acknowledged = start_answer(link).await?;
    ensure!(
        matches!(acknowledged, Control::Started),
        "daemon did not acknowledge process registration"
    );
    link.arm(identity, group.pid());
    Ok(())
}

/// The daemon's answer to the child's start, after the keepalives it sends
/// while it records the start. Fails once it sends nothing for
/// [`timing::EXECUTION_START_TIMEOUT`].
async fn start_answer(link: &mut Link) -> Result<Control> {
    let limit = timing::EXECUTION_START_TIMEOUT;
    loop {
        let control = timeout(limit, link.control()).await.map_err(|_| {
            anyhow::anyhow!(
                "the daemon did not acknowledge the command's start within {}s; \
                 for an agent, `shoal resume` retries",
                limit.as_secs()
            )
        })??;
        if !matches!(control, Control::Keepalive) {
            return Ok(control);
        }
    }
}

fn report_detached_launch(plan: &ExecutionPlan, mode: &Mode, group: &ProcessGroup) -> Result<()> {
    if let Mode::Detached { log, .. } = mode {
        report_launch(&DetachedLaunch {
            execution_id: plan.id.clone(),
            pid: group.pid(),
            log: log.clone(),
        })?;
    }
    Ok(())
}

/// Give the terminal to the child's group, which took it as it started
/// unless its standard input is another file, and continue a child stopped
/// on terminal I/O before then.
fn handoff_terminal(terminal: &mut Option<Terminal>, group: &ProcessGroup) -> Result<()> {
    if let Some(terminal) = terminal {
        terminal.give_to(group.0.as_raw_pid())?;
    }
    group.send(Signal::CONT);
    Ok(())
}

/// The executions whose saved agents and commands the child of `mode`
/// restores: a restore's, and the execution an agent `resumed` in place
/// saved.
fn restored_executions(mode: &Mode, resumed: Option<&ExecutionId>) -> Vec<ExecutionId> {
    let restores = match mode {
        Mode::Recovery { restores, .. } | Mode::Detached { restores, .. } => restores.as_slice(),
        _ => &[],
    };
    restores.iter().chain(resumed).cloned().collect()
}

/// The client the wrapper serves `child`, the agent of `plan`, as, when
/// `mode` runs an agent that speaks ACP.
fn serve_acp_agent(
    caller: Caller<'_>,
    plan: &ExecutionPlan,
    mode: &Mode,
    child: &mut Child,
) -> Result<Option<acp::Client>> {
    (mode.acp())
        .map(|opening| acp::Client::start(caller, plan, opening, child))
        .transpose()
}

/// A command that runs, with the client of its agent when the wrapper
/// serves it as one.
struct Running<'a> {
    child: &'a mut Child,
    group: &'a ProcessGroup,
    client: Option<&'a acp::Client>,
}

impl Running<'_> {
    /// Cancel the running turn of the agent the wrapper serves as client;
    /// another command has no turn the wrapper can cancel.
    fn cancel_turn(&self) {
        if let Some(client) = self.client {
            client.cancel_turn();
        }
    }

    /// Settle the requests of the agent the wrapper serves as client, once
    /// its process exited by itself.
    async fn exited(&self) {
        if let Some(client) = self.client {
            client.settle().await;
        }
    }

    /// Stop the command with `signal`, once its agent's session ended.
    async fn stop(&mut self, signal: Signal) -> Result<ExitStatus> {
        if let Some(client) = self.client {
            client.end().await;
        }
        stop(self.child, self.group, signal).await
    }
}

/// Wait for the child, daemon controls, or a signal and classify the stop;
/// `report` tells the daemon of a signal ending the session. A CI job's
/// `tokens` go to the daemon as they change, and its grants come back.
async fn wait_for_child(
    link: &mut Link,
    running: &mut Running<'_>,
    (mut signals, mut tokens): (ExecutionSignals, Option<JobTokens<'_>>),
    report: SignalReport<'_>,
) -> Result<Outcome> {
    // While the daemon is away the link reattaches in the background and the
    // command keeps the terminal; nothing is written to it.
    let mut cancels = link.turn_cancels();
    loop {
        tokio::select! {
            // A hangup reaches the command and this wrapper together, so the
            // wrapper's signal goes first when both are ready.
            biased;
            _ = signals.hangup.recv() => return end_session(running, Signal::HUP, &report).await,
            _ = signals.terminate.recv() => return end_session(running, Signal::TERM, &report).await,
            _ = signals.interrupt.recv() => return interrupted(running, Signal::INT).await,
            _ = signals.quit.recv() => return interrupted(running, Signal::QUIT).await,
            _ = signals.cancelled.wait_for(|cancelled| *cancelled) => {
                return interrupted(running, Signal::TERM).await;
            }
            () = memory_stop(&mut signals.stopped) => return interrupted(running, Signal::TERM).await,
            Ok(()) = cancels.changed() => running.cancel_turn(),
            status = running.child.wait() => {
                let status = status?;
                running.exited().await;
                let halt = (status.signal())
                    .and_then(Signal::from_named_raw)
                    .and_then(|signal| Halt::ended_by(signal, SignalTarget::Agent));
                return Ok(Outcome::ended(status, halt));
            }
            read = job_tokens::next(&mut tokens) => {
                // A failed send shows as a disconnect at the next receive.
                let _ = link.send(&ExecutionEvent::Tokens(read)).await;
            }
            received = link.recv() => {
                let control = match received {
                    Ok(Received::Detached) => continue,
                    Ok(Received::Reattached) => {
                        if let Some(tokens) = &mut tokens {
                            tokens.report_again();
                        }
                        continue;
                    }
                    Ok(Received::Control(Control::Grant { tokens: granted })) => {
                        if let Some(tokens) = &tokens {
                            tokens.grant(granted);
                        }
                        continue;
                    }
                    Ok(Received::Control(control)) => Ok(control),
                    Err(error) => Err(error),
                };
                if let Ok(Control::OverloadStop { protection, .. }) = &control {
                    eprintln!("shoal: stopping agent: {}; workspace and resource leases retained", protection.cause);
                }
                let status = running.stop(Signal::TERM).await?;
                return Outcome::stopped_by(control, exit_code(status));
            }
        }
    }
}

/// Stop the command whose session `signal` ended, once `report` told the
/// daemon.
async fn end_session(
    running: &mut Running<'_>,
    signal: Signal,
    report: &SignalReport<'_>,
) -> Result<Outcome> {
    let halt = Halt::ended_by(signal, SignalTarget::Wrapper);
    report.send(signal).await;
    let status = running.stop(signal).await?;
    Ok(Outcome::ended(status, halt))
}

/// Stop the command with `signal` as the wrapper's own choice.
async fn interrupted(running: &mut Running<'_>, signal: Signal) -> Result<Outcome> {
    Ok(Outcome::Interrupted(exit_code(running.stop(signal).await?)))
}

struct ExecutionSignals {
    hangup: unix_signal::Signal,
    terminate: unix_signal::Signal,
    interrupt: unix_signal::Signal,
    quit: unix_signal::Signal,
    cancelled: watch::Receiver<bool>,
    /// Protection's stop of an admitted command.
    stopped: Option<watch::Receiver<Option<String>>>,
}

impl ExecutionSignals {
    fn new(mode: &Mode) -> Result<Self> {
        Ok(Self {
            hangup: signal(SignalKind::hangup())?,
            terminate: signal(SignalKind::terminate())?,
            interrupt: signal(SignalKind::interrupt())?,
            quit: signal(SignalKind::quit())?,
            cancelled: super::cancellation(),
            stopped: mode.admission().map(|admission| admission.stops()),
        })
    }
}

/// Resolves once protection stops the admitted command `stopped` follows,
/// never without one.
async fn memory_stop(stopped: &mut Option<watch::Receiver<Option<String>>>) {
    // The admission keeps its sender while the command runs.
    if let Some(stopped) = stopped
        && stopped.wait_for(Option::is_some).await.is_ok()
    {
        return;
    }
    std::future::pending().await
}

/// Thaw the scope the command `pid` runs in, should it be frozen.
fn thaw(pid: u32) {
    if let Ok(Some(scope)) = process::oom::scope_of(pid) {
        let _ = process::control_group::freeze(&scope, false);
    }
}

/// The command's process group; killed when dropped.
struct ProcessGroup(Pid);

impl ProcessGroup {
    fn pid(&self) -> u32 {
        self.0.as_raw_pid().cast_unsigned()
    }

    async fn wait_for_exit(&self) -> Result<()> {
        process::identity::group_exited(self.pid()).await
    }

    /// Send `signal` to the group, which has gone once it fails.
    fn send(&self, signal: Signal) {
        let _ = rustix::process::kill_process_group(self.0, signal);
    }
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        self.send(Signal::KILL);
    }
}

async fn stop(child: &mut Child, group: &ProcessGroup, signal: Signal) -> Result<ExitStatus> {
    // A command that higher-ranked work paused takes the signal only once
    // thawed; thawing one that runs changes nothing.
    thaw(group.pid());
    group.send(signal);
    let graceful_exit = async {
        let status = child.wait().await?;
        group.wait_for_exit().await?;
        Ok::<_, anyhow::Error>(status)
    };
    match timeout(timing::EXECUTION_STOP_GRACE, graceful_exit).await {
        Ok(Ok(status)) => Ok(status),
        // Inventory failure must still force cleanup and preserve the child's
        // status; the daemon independently verifies execution completion.
        Ok(Err(_)) | Err(_) => {
            group.send(Signal::KILL);
            Ok(child.wait().await?)
        }
    }
}

#[cfg(test)]
mod tests;
