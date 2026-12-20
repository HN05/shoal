//! The tracked execution wrapper, which runs a command in its space and
//! reports it to the daemon. See `docs/design/execution.md`.
pub(crate) mod acp;
mod admission;
mod agent_git;
mod cancellation;
mod completion;
mod containers;
mod curve_reads;
mod demo;
mod engine_proxy;
mod input;
mod job_tokens;
mod jobs;
mod launch;
mod link;
mod mode;
mod own_group;
mod pause;
mod program_status;
mod restore;
mod scope_memory;
mod signal_report;
mod spawn;
mod supervise;
mod takeover;
mod tree_memory;
mod wake;

use anyhow::{Context as _, Result, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::TrackedAgent;
use shoal_protocol::space_names::SpaceSelector;
use std::{ffi::OsString, path::PathBuf};

use crate::{caller::Caller, env};
pub use admission::CommandRun;
use admission::{Admission, AfterStop};
pub use cancellation::{cancel, cancellation};
pub use completion::SetupVerificationFailure;
pub use engine_proxy::EngineProxy;
use launch::{run_taken_over, run_tracked};
use mode::Mode;
pub use restore::{RestoreFrom, Restored, resolve_trusted};
use shoal_core::execution::{clear_terminal, recovery};
use shoal_protocol::runs::AdmitAs;

/// `agent` names the agent the command runs; the daemon tells the user when it exits.
pub async fn run(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    command: Vec<OsString>,
    agent: Option<TrackedAgent>,
) -> Result<i32> {
    ensure!(!command.is_empty(), "a command is required after --");
    // The execution acts in its own right, never under what an approval of
    // the command that started it granted.
    let own = caller.paths.in_own_right();
    let caller = Caller {
        paths: &own,
        ..caller
    };
    let ran_agent = agent.is_some();
    let result = run_tracked(caller, workspace, command, Mode::Command, agent).await;
    if ran_agent {
        return result.map(|code| caller.launch.session_exit_code(code));
    }
    result
}

/// A command the user chose, recorded when `shoal stop` interrupts it. A
/// `shoal run` command, `run`, waits for the daemon to admit it by its
/// memory, and runs again after each stop of protection's, once the daemon
/// verified that nothing of the stopped run survives; one inside an
/// admitted command runs at once, since that command's admission counts
/// it.
pub async fn run_command(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    command: Vec<OsString>,
    run: Option<CommandRun>,
) -> Result<i32> {
    ensure!(!command.is_empty(), "a command is required after --");
    let directory = run.as_ref().and_then(|run| run.directory.clone());
    let shoal_run = run.is_some();
    let run = run.filter(|_| !caller.env.is_set(env::ADMITTED_RUN));
    let Some(run) = run else {
        let mode = Mode::Recorded {
            directory,
            shoal_run,
        };
        return run_tracked(caller, workspace, command, mode, None).await;
    };
    run_command_as(caller, workspace, command, (run, AdmitAs::New)).await
}

/// Run the `shoal run` command `run` as [`run_command`] does, asking for
/// its first admission as `first` says.
pub async fn run_command_as(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    command: Vec<OsString>,
    (run, first): (CommandRun, AdmitAs),
) -> Result<i32> {
    let directory = run.directory.clone();
    let mut admit_as = first;
    loop {
        let admission = Admission::wait(caller.paths, &workspace, &run, admit_as.clone()).await?;
        let mode = Mode::Admitted {
            directory: directory.clone(),
            admission: admission.clone(),
        };
        let code = run_tracked(caller, workspace.clone(), command.clone(), mode, None).await?;
        if admission.cancelled() {
            eprintln!("shoal: {} cancelled in the queue", run.key);
            return Ok(if code == 0 { 1 } else { code });
        }
        let stop =
            admission::stop_reason(admission.stopped(), admission.exited_after_pause(), code);
        let Some(reason) = stop else {
            return Ok(code);
        };
        let next = AfterStop::after(admission.left_nothing());
        eprintln!("{}", admission::stopped_message(&run.key, &reason, next));
        if next != AfterStop::RunsAgain {
            return Ok(if code == 0 { 1 } else { code });
        }
        admit_as = AdmitAs::AfterStop {
            stopped: admission.execution(),
        };
    }
}

/// Restore the saved agents and commands of the executions it `restores`,
/// which the daemon forgets only once it records the restored child's start,
/// so failed launches remain recoverable without duplicating sessions.
/// `source` says what made a restore the user runs here, which counts as
/// their interaction with the agent.
pub async fn run_recovery(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    command: Vec<OsString>,
    agent: TrackedAgent,
    (restores, source): (
        Vec<ExecutionId>,
        Option<shoal_protocol::launches::LaunchSource>,
    ),
) -> Result<i32> {
    ensure!(!command.is_empty(), "a restore command is required");
    let claimed = (workspace.clone(), restores.clone());
    let mode = Mode::Recovery { restores, source };
    let ran = run_tracked(caller, workspace, command, mode, Some(agent)).await;
    release_unstarted(caller.paths, claimed).await;
    ran.map(|code| caller.launch.session_exit_code(code))
}

/// Release what a restore in `space` claimed of `restores`, once it ended:
/// a restored agent that started had the daemon forget them already, so this
/// frees only those of one that did not.
async fn release_unstarted(
    paths: &crate::client::connection::CommandPaths,
    (space, restores): (SpaceSelector, Vec<ExecutionId>),
) {
    if restores.is_empty() {
        return;
    }
    let released = crate::client::saved::release(space, restores).send(paths);
    if let Err(error) = released.await {
        eprintln!("warning: the claims of a restore that did not start stay: {error:#}");
    }
}

/// The background half of a detached launch: an ordinary tracked wrapper whose
/// child reads `/dev/null` and writes `log`, or, for an agent that speaks
/// ACP, talks to the wrapper, which starts its session as the file `acp`
/// says. A CI job runs under a jobserver at `jobserver` where one is named,
/// and its runner reaches its container runtime through `engine` where one
/// is named. It stays alive as the execution's wrapper, so stop requests,
/// removal, and recovery see a connected command.
pub async fn run_detached_wrapper(
    caller: Caller<'_>,
    workspace: SpaceId,
    log: PathBuf,
    command: Vec<OsString>,
    agent: Option<TrackedAgent>,
    (job, restores, acp): (bool, Vec<ExecutionId>, Option<PathBuf>),
    (jobserver, engine): (Option<PathBuf>, Option<EngineProxy>),
) -> Result<i32> {
    ensure!(!command.is_empty(), "a command is required after --");
    let acp = acp.as_deref().map(acp::Opening::take).transpose()?;
    let jobserver = jobserver.as_deref().map(jobs::Jobs::at).transpose()?;
    let _engine =
        (engine.map(|engine| engine_proxy::serve(caller.paths, &workspace, engine))).transpose()?;
    let workspace = SpaceSelector::Id(workspace);
    let mode = Mode::Detached {
        log,
        job,
        jobserver,
        restores,
        acp: acp.map(Box::new),
    };
    run_tracked(caller, workspace, command, mode, agent).await
}

/// A demo's wrapper, which records `launch` with its execution and restarts
/// `command` until the demo is stopped; a stopped demo exits 0.
pub async fn run_demo(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    launch: shoal_protocol::demos::Launch,
    command: Vec<OsString>,
) -> Result<i32> {
    ensure!(!command.is_empty(), "a command is required after --");
    clear_terminal();
    let mode = Mode::Demo {
        launch: Box::new(launch),
    };
    run_tracked(caller, workspace, command, mode, None)
        .await
        .map(|_| 0)
}

/// What an agent's wrapper whose binary an upgrade replaced hands the
/// installed one.
pub struct TakenOver {
    pub workspace: SpaceId,
    /// The agent, as the execution registered it, with the model and effort
    /// it runs with.
    pub agent: TrackedAgent,
    /// The descriptor of the wrapper's daemon connection.
    pub connection: i32,
    /// The agent as the daemon saved it, which it restores.
    pub saved: Option<shoal_protocol::executions::LastSession>,
    /// The log a detached agent writes to.
    pub log: Option<PathBuf>,
    /// The command of the agent's launch that began its session, which a
    /// restore runs again once the session it saved is gone.
    pub first_launch: Option<Vec<OsString>>,
}

/// Continue an agent's wrapper whose binary an upgrade replaced with this
/// one: register its execution again and restore the agent.
pub async fn take_over(caller: Caller<'_>, taken: TakenOver) -> Result<i32> {
    run_taken_over(caller, taken)
        .await
        .map(|code| caller.launch.session_exit_code(code))
}

pub async fn publish(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    command: Vec<OsString>,
) -> Result<i32> {
    run_tracked(caller, workspace, command, Mode::Publish, None).await
}

/// Merge the workspace's branch; its worker writes the result as a
/// [`MergeResult`] to `result`.
pub async fn merge(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    options: crate::model::MergeOptions,
    result: PathBuf,
) -> Result<i32> {
    run_tracked(
        caller,
        workspace,
        vec![],
        Mode::Merge { options, result },
        None,
    )
    .await
}

/// What a merge worker writes: what it merged, or why it could not.
pub type MergeResult = std::result::Result<crate::model::MergedBranch, String>;

/// Undo the workspace's latest merge; its worker writes the result as an
/// [`UnmergeResult`] to `result`.
pub async fn unmerge(caller: Caller<'_>, workspace: SpaceSelector, result: PathBuf) -> Result<i32> {
    run_tracked(caller, workspace, vec![], Mode::Unmerge { result }, None).await
}

/// What an unmerge worker writes: what it undid, or why it could not.
pub type UnmergeResult = std::result::Result<crate::model::Unmerged, String>;

/// Run the workspace's setup command, in `worktree` when the space sets up
/// a worktree it writes in place of its own. An error from before it ran, as
/// when the daemon refused it or did not register it, carries
/// [`SetupNotStarted`] as its context.
pub async fn setup(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    worktree: Option<shoal_ids::worktree_ids::WorktreeId>,
) -> Result<i32> {
    let mode = Mode::Setup { worktree };
    let launch = launch::prepare_tracked_launch(caller, workspace, vec![], &mode, None)
        .await
        .context(SetupNotStarted)?;
    launch.run_to_end(caller, &mode).await
}

/// The context of an error that kept setup from starting.
#[derive(Debug)]
pub struct SetupNotStarted;

impl std::fmt::Display for SetupNotStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("setup did not start")
    }
}

#[cfg(test)]
mod tests;
