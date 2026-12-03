//! Supervising a tracked command until it exits or is stopped.
use std::{
    ffi::OsString,
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::ExitStatus,
};

use anyhow::{Context, Result, bail, ensure};
use tokio::{
    process::Child,
    signal::unix::{Signal, SignalKind, signal},
    sync::watch,
    time::timeout,
};

use super::{
    Mode,
    link::{Link, Received, Refused},
    pause::Halt,
    program_status::Reporter,
    recovery, scope_memory,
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
use shoal_protocol::protocol::ScopeMemory;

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
            (None, Some(libc::SIGKILL)) => Self::Killed(code),
            (None, Some(_)) => Self::Interrupted(code),
            (None, None) => Self::Exited(code),
        }
    }

    /// A command stopped with `code` because the daemon sent `control`,
    /// refused its reattachment or went away.
    fn stopped_by(control: Result<Control>, code: i32) -> Result<Self> {
        Ok(match control {
            Ok(Control::OverloadStop {
                recover,
                protection,
                ..
            }) => Self::Paused {
                code,
                stop: Halt::Protection {
                    recover,
                    protection,
                },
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

/// How a supervised command is restored from a saved record and saved for a
/// later restore.
pub(super) struct Saving<'a, F> {
    /// The saved record a restored agent consumes once it is registered.
    pub(crate) restored_from: Option<&'a Path>,
    /// Saves what restores the command before a stop that may end this
    /// wrapper first, a signal ending its session or a system shutdown,
    /// stops it.
    pub(crate) ending: F,
}

/// Launch the command, register its process group, and wait for it to exit
/// or for a stop request. Returns what its scope recorded of its memory,
/// where it ran in a scope of its own.
pub(super) async fn supervise(
    link: &mut Link,
    caller: Caller<'_>,
    plan: &ExecutionPlan,
    command: &[OsString],
    mode: &Mode,
    auth: Option<&AgentLaunch>,
    saving: Saving<'_, impl Fn(&Halt)>,
) -> Result<(Outcome, Option<ScopeMemory>)> {
    let paths: &Paths = caller.paths;
    let signals = ExecutionSignals::new(mode)?;
    let launcher = launcher(plan.tier, caller.env).await;
    // Before the launch, so a kill before its scope is found still shows.
    let baseline = (!launcher.is_empty()).then(scope_memory::Baseline::read);
    let launching = (command, launcher);
    let (mut child, group, _terminal, _scope) = spawn_registered_child(
        (paths, caller.env),
        plan,
        launching,
        mode,
        auth,
        link.status(),
    )?;
    let watch = MemoryWatch::start(baseline, mode, group.pid());
    register_child(link, paths, plan, mode, &group, saving.restored_from).await?;
    let report = SignalReport { paths, plan };
    let outcome = wait_for_child(link, &mut child, &group, signals, saving.ending, report).await?;
    if let Outcome::Exited(code) | Outcome::Interrupted(code) = outcome {
        link.status().agent_exited(code).await;
    }
    // A command owns its process group; descendants do not outlive its lease.
    drop(group);
    let memory = watch.and_then(|watch| watch.finish(outcome.code()));
    Ok((outcome, memory))
}

/// What reads a running command's memory: the scope it runs in, or for an
/// admitted command without one its process tree.
enum MemoryWatch {
    Scope(scope_memory::Watch),
    Tree(tree_memory::Watch),
}

impl MemoryWatch {
    /// Read the memory of the command `pid` of `mode`, in the scope
    /// `baseline` was read for when it has one, telling its admission what
    /// it holds.
    fn start(baseline: Option<scope_memory::Baseline>, mode: &Mode, pid: u32) -> Option<Self> {
        let using = mode.admission().map(|admission| admission.usage());
        match (baseline, using) {
            (Some(baseline), using) => Some(Self::Scope(baseline.watch(pid, using))),
            (None, Some(using)) => Some(Self::Tree(tree_memory::Watch::start(pid, using))),
            (None, None) => None,
        }
    }

    /// What the reads recorded once the command ended with `code`.
    fn finish(self, code: i32) -> Option<ScopeMemory> {
        match self {
            Self::Scope(watch) => watch.finish(code),
            Self::Tree(watch) => Some(watch.finish()),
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
    paths: &Paths,
    plan: &ExecutionPlan,
    mode: &Mode,
    group: &ProcessGroup,
    recovery_record: Option<&Path>,
) -> Result<()> {
    let restored = matches!(mode, Mode::Recovery { .. }) || recovery_record.is_some();
    let records = restored_records(mode, recovery_record);
    register_process(link, group, restored, &records).await?;
    consume_recovery_records(&records)?;
    if !records.is_empty() {
        record_consumed(paths, plan).await;
    }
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
    let group = ProcessGroup(child.id().context("child PID unavailable")? as i32);
    scope.command(group.pid())?;
    handoff_terminal(&mut terminal, &group)?;
    Ok((child, group, terminal, scope))
}

async fn register_process(
    link: &mut Link,
    group: &ProcessGroup,
    restored: bool,
    records: &[&Path],
) -> Result<()> {
    let identity = process::identity::capture(group.pid())?;
    link.send(&ExecutionEvent::Started {
        child: identity.clone(),
        group_id: group.pid(),
        restored,
        restored_from: records.iter().map(|record| record.to_path_buf()).collect(),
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
        terminal.give_to(group.0)?;
    }
    group.send(libc::SIGCONT);
    Ok(())
}

/// The saved records the child of `mode` restores from: a restore's, and
/// the `recovery_record` an agent resumed in place restores from.
fn restored_records<'a>(mode: &'a Mode, recovery_record: Option<&'a Path>) -> Vec<&'a Path> {
    let records = match mode {
        Mode::Recovery { records, .. } => records.as_slice(),
        _ => &[],
    };
    (records.iter().map(PathBuf::as_path))
        .chain(recovery_record)
        .collect()
}

/// Have the daemon record what the space saved once this restore consumed
/// its records: a refresh meanwhile, such as another restore's start in the
/// space, may have recorded them again. The agent runs either way.
async fn record_consumed(paths: &Paths, plan: &ExecutionPlan) {
    let space = shoal_protocol::space_names::SpaceSelector::id(&plan.space.id);
    let daemon = crate::client::connection::CommandPaths::from(paths.clone());
    if let Err(error) = crate::client::saved::record(space).send(&daemon).await {
        eprintln!("warning: the daemon did not hear the restore consumed its records: {error:#}");
    }
}

fn consume_recovery_records(records: &[&Path]) -> Result<()> {
    for record in records {
        recovery::consume(record)?;
    }
    Ok(())
}

/// Wait for the child, daemon controls, or a signal and classify the stop;
/// `report` tells the daemon of a signal ending the session.
async fn wait_for_child(
    link: &mut Link,
    child: &mut Child,
    group: &ProcessGroup,
    mut signals: ExecutionSignals,
    ending: impl Fn(&Halt),
    report: SignalReport<'_>,
) -> Result<Outcome> {
    // While the daemon is away the link reattaches in the background and the
    // command keeps the terminal; nothing is written to it.
    loop {
        tokio::select! {
            // A hangup reaches the command and this wrapper together, so the
            // wrapper's signal goes first when both are ready.
            biased;
            _ = signals.hangup.recv() => return end_session(child, group, libc::SIGHUP, &ending, &report).await,
            _ = signals.terminate.recv() => return end_session(child, group, libc::SIGTERM, &ending, &report).await,
            _ = signals.interrupt.recv() => return interrupted(child, group, libc::SIGINT).await,
            _ = signals.quit.recv() => return interrupted(child, group, libc::SIGQUIT).await,
            _ = signals.cancelled.wait_for(|cancelled| *cancelled) => {
                return interrupted(child, group, libc::SIGTERM).await;
            }
            () = memory_stop(&mut signals.stopped) => return interrupted(child, group, libc::SIGTERM).await,
            status = child.wait() => {
                let status = status?;
                let halt = status.signal().and_then(|signal| Halt::ended_by(signal, SignalTarget::Agent));
                return Ok(Outcome::ended(status, halt));
            }
            received = link.recv() => {
                let control = match received {
                    Ok(Received::Detached | Received::Reattached) => continue,
                    Ok(Received::Control(control)) => Ok(control),
                    Err(error) => Err(error),
                };
                if let Ok(Control::OverloadStop { protection, .. }) = &control {
                    eprintln!("shoal: stopping agent: {}; workspace and resource leases retained", protection.cause);
                }
                if let Ok(Control::Pause { cause, shutdown: true, .. }) = &control {
                    ending(&Halt::Shutdown { cause: cause.clone() });
                }
                let status = stop(child, group, libc::SIGTERM).await?;
                return Outcome::stopped_by(control, exit_code(status));
            }
        }
    }
}

/// Stop the command whose session `signal` ended. It runs after `ending`
/// saved what restores the command and `report` told the daemon, since the
/// session's end, such as a shutdown, may kill this wrapper before the
/// command exits.
async fn end_session(
    child: &mut Child,
    group: &ProcessGroup,
    signal: i32,
    ending: impl Fn(&Halt),
    report: &SignalReport<'_>,
) -> Result<Outcome> {
    let halt = Halt::ended_by(signal, SignalTarget::Wrapper);
    if let Some(halt) = &halt {
        ending(halt);
    }
    report.send(signal).await;
    let status = stop(child, group, signal).await?;
    Ok(Outcome::ended(status, halt))
}

/// Stop the command with `signal` as the wrapper's own choice.
async fn interrupted(child: &mut Child, group: &ProcessGroup, signal: i32) -> Result<Outcome> {
    Ok(Outcome::Interrupted(exit_code(
        stop(child, group, signal).await?,
    )))
}

struct ExecutionSignals {
    hangup: Signal,
    terminate: Signal,
    interrupt: Signal,
    quit: Signal,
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

/// The command's process group; killed when dropped.
struct ProcessGroup(i32);

impl ProcessGroup {
    fn pid(&self) -> u32 {
        self.0 as u32
    }

    async fn wait_for_exit(&self) -> Result<()> {
        process::identity::group_exited(self.pid()).await
    }

    fn send(&self, signal: i32) {
        // SAFETY: this is the process group of the child just spawned here.
        unsafe {
            libc::kill(-self.0, signal);
        }
    }
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        self.send(libc::SIGKILL);
    }
}

async fn stop(child: &mut Child, group: &ProcessGroup, signal: i32) -> Result<ExitStatus> {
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
            group.send(libc::SIGKILL);
            Ok(child.wait().await?)
        }
    }
}

#[cfg(test)]
mod tests;
