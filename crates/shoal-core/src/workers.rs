//! The command lines that start Shoal's workers, the hidden `internal`
//! commands Shoal runs in processes of their own.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::TrackedAgent;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transfer::Claim;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::Result;

use crate::{agent::ModelChoice, paths::Paths};
use shoal_protocol::sessions::HostName;

/// The hidden command that holds every worker below.
pub const GROUP: &str = "internal";
pub const HERDR_WATCH: &str = "herdr-watch";
pub const PLACE_WATCH: &str = "place-watch";
pub const MERGE: &str = "merge";
pub const UNMERGE: &str = "unmerge";
pub const DETACHED: &str = "detached";
pub const SESSION: &str = "session";
pub const DEMO: &str = "demo";
pub const PLACE_DEMO: &str = "place-demo";
pub const SECRET_TOOL: &str = "secret-tool";
pub const PUSH_GATE: &str = "push-gate";
pub const GIT_CREDENTIAL: &str = "git-credential";
pub const QUEUE_START: &str = "queue-start";
pub const OPERATION: &str = "operation";
pub const IMPORT_MOVED: &str = "import-moved";
pub const PLACE_SESSIONS: &str = "place-sessions";
pub const PLACE: &str = "place";
pub const LAUNCH: &str = "launch";
pub const COPY_IGNORED: &str = "copy-ignored";
pub(crate) const MENU_ROWS: &str = "menu-rows";
pub(crate) const MENU_NEXT: &str = "menu-next";
pub const APPROVAL_ROWS: &str = "approval-rows";
pub const APPROVAL_DECIDE: &str = "approval-decide";
pub const PROXY_REPORT: &str = "proxy-report";
pub const TAKE_OVER: &str = "take-over";
pub const ATTACH: &str = "attach";
pub const SHOW_DEMO: &str = "show-demo";

/// An approval decision the picker's decision worker makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Approve,
    Deny,
}

pub enum Worker<'a> {
    /// Close `place` of `host` once `workspace` completes or is removed,
    /// while it is the `instance` the watch began with; the completion at
    /// `kept_at` predates the watch.
    PlaceWatch {
        host: HostName,
        workspace: &'a SpaceId,
        place: &'a str,
        instance: Option<&'a str>,
        kept_at: Option<&'a str>,
    },
    Merge {
        plan: &'a str,
        result: &'a Path,
    },
    Unmerge {
        plan: &'a str,
        result: &'a Path,
    },
    Detached {
        workspace: &'a SpaceId,
        log: &'a Path,
        agent: Option<&'a TrackedAgent>,
        /// It runs a CI job the daemon's runner claimed.
        job: bool,
        /// The executions whose saved agents and commands its agent takes
        /// once it starts.
        restores: &'a [ExecutionId],
        command: &'a [OsString],
    },
    /// A tool run through its secret launcher in `launchers`; the launcher
    /// appends the tool's arguments.
    SecretTool {
        launchers: &'a Path,
        tool: &'a str,
    },
    /// Git's remote helper for an agent's pushes; the launcher appends the
    /// remote and URL Git gives it.
    PushGate,
    /// Git's credential helper for an agent's Git over HTTPS; Git appends
    /// the operation.
    GitCredential,
    /// A tracked agent of a workspace or a chat inside a new place a host
    /// opened, which takes the saved agents and commands of the executions
    /// it `restores` once it starts. With `close_in`, the place of that host
    /// closes once the workspace is done.
    Session {
        space: &'a SpaceId,
        agent: &'a TrackedAgent,
        restores: &'a [ExecutionId],
        command: &'a [OsString],
        host: HostName,
        close_in: Option<HostName>,
        /// The user restores the agent by hand, which counts as their
        /// interaction with it.
        manual: bool,
    },
    /// A demo's wrapper; `launch` is its JSON [`shoal_protocol::demos::Launch`].
    Demo {
        workspace: &'a SpaceId,
        launch: &'a str,
        command: &'a [OsString],
    },
    /// Place the demo `demo`, the JSON of its
    /// [`Unplaced`](shoal_protocol::demos::Unplaced), of `workspace` through
    /// a terminal host, running `command`, for the daemon's start of it.
    PlaceDemo {
        workspace: &'a SpaceId,
        demo: &'a str,
        command: &'a [OsString],
    },
    /// Run the operation whose order the daemon writes to standard input.
    Operation,
    /// Continue the spaces of the package another joined machine moves
    /// here, or hands over as it shuts down, which the daemon writes to
    /// standard input, claimed at the hub as `claim` says, with their
    /// agents' restores queued when `resume`.
    ImportMoved {
        claim: &'a Claim,
        resume: bool,
    },
    /// Put the session files whose list the daemon writes to standard
    /// input where this machine's agents look for them, under the settings
    /// of `repository`, else of the global config, as a start that another
    /// joined machine forks a session for needs.
    PlaceSessions {
        repository: Option<&'a RepositoryId>,
    },
    /// Start an admitted queue entry where its launching terminal would.
    QueueStart {
        entry: &'a str,
    },
    /// Carry out the plan in the environment, a recorded space's agent or a
    /// workspace's shell, in the place `host` opened for it, `focused` when
    /// it shows the place, closing it once a workspace is done when
    /// `close_when_done` is set; without a host, in no place, for an agent
    /// that runs its own way.
    Place {
        host: Option<HostName>,
        close_when_done: bool,
        focused: bool,
    },
    /// Copy the checkout's ignored files but those `exclude` matches, then
    /// run setup.
    CopyIgnored {
        exclude: &'a [String],
        setup_cmd: Option<&'a Path>,
    },
    /// Print a bare `shoal` picker view's rows, by its name.
    MenuRows {
        view: &'a str,
    },
    /// Print the fzf actions that switch the picker to its next view.
    MenuNext,
    /// Print the `shoal approvals` picker's rows, of `space` only when given.
    ApprovalRows {
        space: Option<&'a SpaceSelector>,
    },
    /// Make `decision` on the request whose picker row the picker appends.
    ApprovalDecide {
        decision: Decision,
    },
    /// Send `report`, the JSON of a proxy's report, for a wrapper of an
    /// older release that the upgraded daemon no longer speaks to.
    ProxyReport {
        report: &'a str,
    },
    /// Run the command a launch file carries, for a place whose host cannot
    /// set its environment.
    Launch {
        file: &'a Path,
    },
    /// Attach the terminal this runs on, which a user on another machine
    /// views, to an agent's session of `space`, as `viewer`, the JSON of a
    /// [`shoal_protocol::attaching::Viewer`], asks, writing the session it
    /// chose to descriptor `report`; `machine` names this machine.
    Attach {
        space: &'a SpaceId,
        viewer: &'a str,
        machine: &'a str,
        report: i32,
    },
    /// Show the demo `name`, which runs in `place`, the JSON of its
    /// [`Origin`](shoal_protocol::sessions::Origin), on the terminal this
    /// runs on, which a user on another machine views, as its host shows a
    /// place to another machine, where that user's app for the host, if
    /// any, reports `app`; `machine` names this machine.
    ShowDemo {
        name: &'a str,
        place: &'a str,
        machine: &'a str,
        app: Option<&'a str>,
    },
    /// Continue an agent's wrapper whose binary an upgrade replaced: resume
    /// the agent of `workspace` as the daemon `saved` it, over the daemon
    /// connection at descriptor `connection`,
    /// writing to `log` when detached. Wrappers of earlier releases start
    /// it, so it only gains optional arguments.
    TakeOver {
        workspace: &'a SpaceId,
        agent: &'a TrackedAgent,
        connection: i32,
        saved: Option<&'a shoal_protocol::executions::LastSession>,
        log: Option<&'a Path>,
        /// The command of the agent's launch that began its session, which
        /// a restore runs again once the session it saved is gone.
        first_launch: Option<&'a [OsString]>,
    },
}

/// The worker options that carry `model`, as `--model` and `--effort` take
/// them.
fn model_args(model: &ModelChoice) -> Vec<OsString> {
    [("--model", &model.model), ("--effort", &model.effort)]
        .into_iter()
        .filter_map(|(flag, value)| Some([flag.into(), value.as_deref()?.into()]))
        .flatten()
        .collect()
}

/// The worker option that carries `agent`'s `--permission` narrowing, as
/// JSON; none without one.
fn narrowing_args(agent: &TrackedAgent) -> Vec<OsString> {
    match agent.narrowing.is_empty() {
        true => Vec::new(),
        false => vec![
            "--narrowing".into(),
            serde_json::to_string(&agent.narrowing)
                .expect("a narrowing serializes")
                .into(),
        ],
    }
}

/// The worker option that says `agent` begins a new session; none when it
/// continues or forks one.
fn new_session_arg(agent: &TrackedAgent) -> Option<OsString> {
    agent.new_session.then(|| "--new-session".into())
}

/// This executable for a command a terminal or session runs as typed,
/// naming the state directory even when it is the default, so a
/// `SHOAL_STATE_DIR` in the place's environment cannot redirect it. It shows
/// text to the person at that terminal whatever `SHOAL_OUTPUT` it has.
pub fn shoal_argv(paths: &Paths) -> Result<Vec<OsString>> {
    Ok(vec![
        crate::process::executable::invoked_executable()?.into_os_string(),
        "--state-dir".into(),
        paths.state.clone().into_os_string(),
        "--text".into(),
    ])
}

/// The command that starts the worker `argv` in a session of its own, apart
/// from the process starting it and its terminal, and from the service this
/// process runs as where [`crate::service::apart`] can, with the
/// environment this process [hands down](crate::env::hand_down); the caller
/// sets its standard streams, its own variables and directory.
pub fn detached_command(argv: &[OsString]) -> tokio::process::Command {
    let mut argv = crate::service::apart::current().iter().chain(argv);
    let mut command = tokio::process::Command::new(argv.next().expect("a worker has a program"));
    command.args(argv);
    crate::env::hand_down(command.as_std_mut());
    // SAFETY: setsid detaches the forked child without allocating, before exec.
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()?;
            Ok(())
        });
    }
    command
}

/// The program that runs `worker`. The workers an agent's environment names
/// for its whole run start through the [`crate::executable_link`] of
/// `state`, which outlives a move of Shoal's install; the rest start this
/// executable.
fn program(state: &Path, worker: &Worker<'_>) -> Result<PathBuf> {
    Ok(match worker {
        Worker::GitCredential | Worker::PushGate | Worker::SecretTool { .. } => {
            crate::executable_link::path(state)
        }
        _ => crate::process::executable::invoked_executable()?,
    })
}

/// Build an argv for this executable, preserving the caller's resolved globals.
/// The output format is explicit, so an inherited `SHOAL_OUTPUT` cannot change it.
pub fn internal_command(paths: &Paths, json: bool, worker: Worker<'_>) -> Result<Vec<OsString>> {
    internal_command_for(&paths.state, json, worker)
}

/// [`internal_command`] for the state directory `state`.
pub(crate) fn internal_command_for(
    state: &Path,
    json: bool,
    worker: Worker<'_>,
) -> Result<Vec<OsString>> {
    let mut argv = vec![program(state, &worker)?.into_os_string()];
    argv.extend(arguments(state, json, worker));
    Ok(argv)
}

/// The arguments of [`internal_command`] after its program, for a caller
/// that runs another binary, such as a wrapper that continues from the
/// installed one once an update removed the file this process runs.
pub fn internal_arguments(paths: &Paths, json: bool, worker: Worker<'_>) -> Vec<OsString> {
    arguments(&paths.state, json, worker)
}

/// The arguments that run `worker` with the state directory `state`.
fn arguments(state: &Path, json: bool, worker: Worker<'_>) -> Vec<OsString> {
    let mut args = vec![
        "--state-dir".into(),
        state.as_os_str().to_owned(),
        if json { "--json" } else { "--text" }.into(),
    ];
    args.push(GROUP.into());
    match worker {
        Worker::PlaceWatch {
            host,
            workspace,
            place,
            instance,
            kept_at,
        } => {
            args.extend([
                PLACE_WATCH.into(),
                host.as_str().into(),
                workspace.as_str().into(),
                place.into(),
            ]);
            if let Some(instance) = instance {
                args.extend(["--instance".into(), instance.into()]);
            }
            if let Some(head) = kept_at {
                args.extend(["--kept-at".into(), head.into()]);
            }
        }
        Worker::Merge { plan, result } => {
            args.extend([
                MERGE.into(),
                "--result".into(),
                result.as_os_str().to_owned(),
            ]);
            args.push(plan.into());
        }
        Worker::Unmerge { plan, result } => {
            args.extend([
                UNMERGE.into(),
                "--result".into(),
                result.as_os_str().to_owned(),
            ]);
            args.push(plan.into());
        }
        Worker::Detached {
            workspace,
            log,
            agent,
            job,
            restores,
            command,
        } => {
            args.extend([
                DETACHED.into(),
                workspace.as_str().into(),
                "--log".into(),
                log.as_os_str().to_owned(),
            ]);
            if let Some(agent) = agent {
                args.extend(["--agent".into(), agent.name.name().into()]);
                args.extend(model_args(&agent.model));
                args.extend(["--mode".into(), agent.mode.as_str().into()]);
                args.extend(narrowing_args(agent));
                args.extend(new_session_arg(agent));
            }
            if job {
                args.push("--job".into());
            }
            for restored in restores {
                args.extend(["--restores".into(), restored.as_str().into()]);
            }
            args.push("--".into());
            args.extend_from_slice(command);
        }
        Worker::SecretTool { launchers, tool } => {
            args.extend([
                SECRET_TOOL.into(),
                launchers.as_os_str().to_owned(),
                tool.into(),
                "--".into(),
            ]);
        }
        Worker::PushGate => args.push(PUSH_GATE.into()),
        Worker::GitCredential => args.push(GIT_CREDENTIAL.into()),
        Worker::Session {
            space,
            agent,
            restores,
            command,
            host,
            close_in,
            manual,
        } => {
            args.extend([
                SESSION.into(),
                space.as_str().into(),
                agent.name.name().into(),
            ]);
            args.extend(model_args(&agent.model));
            args.extend(["--mode".into(), agent.mode.as_str().into()]);
            args.extend(narrowing_args(agent));
            args.extend(new_session_arg(agent));
            args.extend(["--host".into(), host.as_str().into()]);
            for restored in restores {
                args.extend(["--restores".into(), restored.as_str().into()]);
            }
            if let Some(host) = close_in {
                args.extend(["--close-in".into(), host.as_str().into()]);
            }
            if manual {
                args.push("--manual".into());
            }
            args.push("--".into());
            args.extend_from_slice(command);
        }
        Worker::Demo {
            workspace,
            launch,
            command,
        } => {
            args.extend([
                DEMO.into(),
                workspace.as_str().into(),
                "--launch".into(),
                launch.into(),
                "--".into(),
            ]);
            args.extend_from_slice(command);
        }
        Worker::PlaceDemo {
            workspace,
            demo,
            command,
        } => {
            args.extend([
                PLACE_DEMO.into(),
                workspace.as_str().into(),
                "--demo".into(),
                demo.into(),
                "--".into(),
            ]);
            args.extend_from_slice(command);
        }
        Worker::Operation => args.push(OPERATION.into()),
        Worker::ImportMoved { claim, resume } => {
            args.push(IMPORT_MOVED.into());
            match claim {
                Claim::Plain => {}
                Claim::Move(ticket) => args.extend(["--ticket".into(), ticket.into()]),
                Claim::Takeover => args.push("--takeover".into()),
            }
            if !resume {
                args.push("--no-resume".into());
            }
        }
        Worker::PlaceSessions { repository } => {
            args.push(PLACE_SESSIONS.into());
            if let Some(repository) = repository {
                args.extend(["--repository".into(), repository.as_str().into()]);
            }
        }
        Worker::QueueStart { entry } => args.extend([QUEUE_START.into(), entry.into()]),
        Worker::Place {
            host,
            close_when_done,
            focused,
        } => {
            args.push(PLACE.into());
            if let Some(host) = host {
                args.extend(["--host".into(), host.as_str().into()]);
            }
            if close_when_done {
                args.push("--close-when-done".into());
            }
            if focused {
                args.push("--focused".into());
            }
        }
        Worker::CopyIgnored { exclude, setup_cmd } => {
            args.push(COPY_IGNORED.into());
            // Joined, so a pattern starting with a dash stays its value.
            args.extend(
                exclude
                    .iter()
                    .map(|pattern| format!("--exclude={pattern}").into()),
            );
            if let Some(setup_cmd) = setup_cmd {
                args.extend(["--".into(), setup_cmd.as_os_str().to_owned()]);
            }
        }
        Worker::MenuRows { view } => args.extend([MENU_ROWS.into(), view.into()]),
        Worker::MenuNext => args.push(MENU_NEXT.into()),
        Worker::ApprovalRows { space } => {
            args.push(APPROVAL_ROWS.into());
            if let Some(space) = space {
                args.extend(["--space".into(), space.to_string().into()]);
            }
        }
        Worker::Attach {
            space,
            viewer,
            machine,
            report,
        } => args.extend([
            ATTACH.into(),
            space.as_str().into(),
            "--viewer".into(),
            viewer.into(),
            "--machine".into(),
            machine.into(),
            "--report".into(),
            report.to_string().into(),
        ]),
        Worker::ShowDemo {
            name,
            place,
            machine,
            app,
        } => {
            args.extend([
                SHOW_DEMO.into(),
                name.into(),
                "--place".into(),
                place.into(),
                "--machine".into(),
                machine.into(),
            ]);
            if let Some(app) = app {
                args.extend(["--app".into(), app.into()]);
            }
        }
        Worker::ApprovalDecide { decision } => {
            let decision = match decision {
                Decision::Approve => "approve",
                Decision::Deny => "deny",
            };
            args.extend([APPROVAL_DECIDE.into(), decision.into()]);
        }
        Worker::ProxyReport { report } => args.extend([PROXY_REPORT.into(), report.into()]),
        Worker::Launch { file } => args.extend([LAUNCH.into(), file.as_os_str().to_owned()]),
        Worker::TakeOver {
            workspace,
            agent,
            connection,
            saved,
            log,
            first_launch,
        } => {
            args.extend([
                TAKE_OVER.into(),
                workspace.as_str().into(),
                "--agent".into(),
                agent.name.name().into(),
            ]);
            args.extend(model_args(&agent.model));
            args.extend(["--mode".into(), agent.mode.as_str().into()]);
            args.extend(narrowing_args(agent));
            args.extend(["--connection".into(), connection.to_string().into()]);
            if let Some(saved) = saved {
                let saved = serde_json::to_string(saved).expect("a saved agent serializes");
                args.extend(["--saved".into(), saved.into()]);
            }
            if let Some(log) = log {
                args.extend(["--log".into(), log.as_os_str().to_owned()]);
            }
            if let Some(first_launch) = first_launch {
                args.push("--".into());
                args.extend(first_launch.iter().cloned());
            }
        }
    }
    args
}

#[cfg(test)]
mod tests;
