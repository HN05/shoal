use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::run_ids::RunId;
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

pub const GROUP: &str = "internal";
pub const HERDR_WATCH: &str = "herdr-watch";
pub const PLACE_WATCH: &str = "place-watch";
pub const MERGE: &str = "merge";
pub const DETACHED: &str = "detached";
pub const RUNNER: &str = "runner";
pub const FOLLOW_RUN: &str = "follow-run";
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
pub const SPACE_OVERVIEW: &str = "space-overview";
pub const ENTITY_DETAILS: &str = "entity-details";
pub const PROXY_REPORT: &str = "proxy-report";
pub const TAKE_OVER: &str = "take-over";
pub const ATTACH: &str = "attach";
pub const SHOW_DEMO: &str = "show-demo";
pub const GATEWAY: &str = "gateway";
pub const RESUME_HERE: &str = "resume-here";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Approve,
    Deny,
}

/// The socket a CI job's wrapper serves the container runtime's API on,
/// and the runtime's own socket it forwards each request to.
#[derive(Debug, Clone, Copy)]
pub struct EngineProxy<'a> {
    pub socket: &'a Path,
    pub upstream: &'a Path,
}

pub enum Worker<'a> {
    PlaceWatch {
        host: HostName,
        workspace: &'a SpaceId,
        place: &'a str,
        /// The watch closes the place only while it is this instance.
        instance: Option<&'a str>,
        /// The completion at this time predates the watch.
        kept_at: Option<&'a str>,
    },
    Merge {
        plan: &'a str,
        result: &'a Path,
    },
    Detached {
        workspace: &'a SpaceId,
        log: &'a Path,
        agent: Option<&'a TrackedAgent>,
        job: bool,
        /// The fifo of the CI job's jobserver, which the wrapper makes.
        jobserver: Option<&'a Path>,
        /// The container runtime's API the wrapper serves the CI job's
        /// runner through its own socket.
        engine: Option<EngineProxy<'a>>,
        restores: &'a [ExecutionId],
        /// The file that says how the wrapper starts the session of the
        /// agent it serves as ACP client, for an agent that speaks ACP.
        acp: Option<&'a Path>,
        command: &'a [OsString],
    },
    /// Runs a `shoal run` command its caller handed over, with the caller's
    /// environment, writing to the run's output file.
    Runner {
        run: &'a RunId,
        workspace: &'a SpaceId,
        /// The file the runner writes the run's result to before it reports
        /// it.
        result: &'a Path,
        /// The JSON of the run's [`CommandKey`](shoal_protocol::runs::CommandKey).
        key: &'a str,
        /// The JSON of what a configured command runs as.
        configured: Option<&'a str>,
        now: bool,
        directory: Option<&'a Path>,
        /// When a run a package carried here first asked for admission on
        /// the machine it left.
        arrived_at: Option<shoal_protocol::time::UnixTime>,
        command: &'a [OsString],
    },
    /// The `shoal run` client that follows a run it handed over, printing
    /// the run's output from the files `output` names.
    FollowRun {
        run: &'a RunId,
        output: &'a shoal_protocol::handed_runs::RunOutput,
    },
    /// The launcher appends the tool's arguments.
    SecretTool {
        launchers: &'a Path,
        tool: &'a str,
    },
    /// Git's remote helper: the launcher appends the remote and URL Git gives
    /// it.
    PushGate,
    /// Git's credential helper: Git appends the operation.
    GitCredential,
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
    Demo {
        workspace: &'a SpaceId,
        /// The JSON of a [`shoal_protocol::demos::Launch`].
        launch: &'a str,
        command: &'a [OsString],
    },
    PlaceDemo {
        workspace: &'a SpaceId,
        /// The JSON of an [`Unplaced`](shoal_protocol::demos::Unplaced).
        demo: &'a str,
        command: &'a [OsString],
    },
    /// The daemon writes the operation's order to standard input.
    Operation,
    /// The daemon writes the gateway's startup to standard input.
    Gateway,
    /// The daemon writes the moved package to standard input.
    ImportMoved {
        claim: &'a Claim,
        resume: bool,
    },
    /// The daemon writes the list of session files to standard input.
    PlaceSessions {
        repository: Option<&'a RepositoryId>,
    },
    PlaceRestoredSessions,
    QueueStart {
        entry: &'a str,
    },
    Place {
        host: Option<HostName>,
        close_when_done: bool,
        focused: bool,
    },
    CopyIgnored {
        exclude: &'a [String],
        setup_cmd: Option<&'a Path>,
    },
    MenuRows {
        view: &'a str,
    },
    MenuNext,
    ApprovalRows {
        space: Option<&'a SpaceSelector>,
    },
    ApprovalDecide {
        decision: Decision,
    },
    /// A picker's preview of the overview of the space whose ID the picker
    /// appends.
    SpaceOverview,
    EntityDetails {
        space: Option<&'a SpaceSelector>,
    },
    /// This worker serves a wrapper of an older release that the upgraded
    /// daemon no longer speaks to.
    ProxyReport {
        report: &'a str,
    },
    /// This worker serves a place whose host cannot set its environment.
    Launch {
        file: &'a Path,
    },
    Attach {
        space: &'a SpaceId,
        /// The JSON of a [`shoal_protocol::attaching::Viewer`].
        viewer: &'a str,
        machine: &'a str,
        /// The descriptor the worker writes the session it chose to.
        report: i32,
    },
    ShowDemo {
        name: &'a str,
        /// The JSON of an [`Origin`](shoal_protocol::sessions::Origin).
        place: &'a str,
        machine: &'a str,
        app: Option<&'a str>,
    },
    /// Wrappers of earlier releases start it, so it only gains optional
    /// arguments.
    TakeOver {
        workspace: &'a SpaceId,
        agent: &'a TrackedAgent,
        /// The descriptor of the daemon connection the agent continues over.
        connection: i32,
        saved: Option<&'a shoal_protocol::executions::LastSession>,
        log: Option<&'a Path>,
        /// The command of the launch that began the agent's session, which a
        /// restore runs again once the session it saved is gone.
        first_launch: Option<&'a [OsString]>,
    },
}

fn model_args(model: &ModelChoice) -> Vec<OsString> {
    [("--model", &model.model), ("--effort", &model.effort)]
        .into_iter()
        .filter_map(|(flag, value)| Some([flag.into(), value.as_deref()?.into()]))
        .flatten()
        .collect()
}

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

fn new_session_args(agent: &TrackedAgent) -> Vec<OsString> {
    match agent.new_session {
        Some(opens) => vec!["--new-session".into(), opens.as_str().into()],
        None => Vec::new(),
    }
}

/// Names the state directory even when it is the default, so a
/// `SHOAL_STATE_DIR` in the place's environment cannot redirect it.
pub fn shoal_argv(paths: &Paths) -> Result<Vec<OsString>> {
    Ok(vec![
        crate::process::executable::invoked_executable()?.into_os_string(),
        "--state-dir".into(),
        paths.state.clone().into_os_string(),
        "--text".into(),
    ])
}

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

/// The workers an agent's environment names for its whole run start through the
/// [`crate::executable_link`], which outlives a move of Shoal's install.
fn program(state: &Path, worker: &Worker<'_>) -> Result<PathBuf> {
    Ok(match worker {
        Worker::GitCredential | Worker::PushGate | Worker::SecretTool { .. } => {
            crate::executable_link::path(state)
        }
        _ => crate::process::executable::invoked_executable()?,
    })
}

/// The output format is explicit, so an inherited `SHOAL_OUTPUT` cannot change
/// it.
pub fn internal_command(paths: &Paths, json: bool, worker: Worker<'_>) -> Result<Vec<OsString>> {
    internal_command_for(&paths.state, json, worker)
}

pub fn internal_command_for(state: &Path, json: bool, worker: Worker<'_>) -> Result<Vec<OsString>> {
    let mut argv = vec![program(state, &worker)?.into_os_string()];
    argv.extend(arguments(state, json, worker));
    Ok(argv)
}

/// The command a terminal that resumes programs runs in the place where the
/// agent of `execution` ran, to restore that agent there. It starts through
/// the [`crate::executable_link`], so it outlives an upgrade.
pub fn resume_here_command(state: &Path, execution: &ExecutionId) -> Vec<OsString> {
    let mut argv = resume_here_prefix(state);
    argv.push(execution.as_str().into());
    argv
}

/// [`resume_here_command`] without the execution's ID, which a terminal's
/// rule matches as a UUID.
pub fn resume_here_prefix(state: &Path) -> Vec<OsString> {
    let mut argv = vec![crate::executable_link::path(state).into_os_string()];
    argv.extend(common_arguments(state, false));
    argv.push(RESUME_HERE.into());
    argv
}

pub fn internal_arguments(paths: &Paths, json: bool, worker: Worker<'_>) -> Vec<OsString> {
    arguments(&paths.state, json, worker)
}

fn common_arguments(state: &Path, json: bool) -> [OsString; 4] {
    [
        "--state-dir".into(),
        state.as_os_str().to_owned(),
        if json { "--json" } else { "--text" }.into(),
        GROUP.into(),
    ]
}

fn arguments(state: &Path, json: bool, worker: Worker<'_>) -> Vec<OsString> {
    let mut args = Vec::from(common_arguments(state, json));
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
        Worker::Detached {
            workspace,
            log,
            agent,
            job,
            jobserver,
            engine,
            restores,
            acp,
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
                args.extend(new_session_args(agent));
            }
            if job {
                args.push("--job".into());
            }
            if let Some(fifo) = jobserver {
                args.extend(["--jobserver".into(), fifo.as_os_str().to_owned()]);
            }
            if let Some(engine) = engine {
                args.extend([
                    "--engine-socket".into(),
                    engine.socket.as_os_str().to_owned(),
                ]);
                args.extend([
                    "--engine-upstream".into(),
                    engine.upstream.as_os_str().to_owned(),
                ]);
            }
            for restored in restores {
                args.extend(["--restores".into(), restored.as_str().into()]);
            }
            if let Some(opening) = acp {
                args.extend(["--acp".into(), opening.as_os_str().to_owned()]);
            }
            args.push("--".into());
            args.extend_from_slice(command);
        }
        Worker::Runner {
            run,
            workspace,
            result,
            key,
            configured,
            now,
            directory,
            arrived_at,
            command,
        } => {
            args.extend([
                RUNNER.into(),
                run.as_str().into(),
                workspace.as_str().into(),
                "--result".into(),
                result.as_os_str().to_owned(),
                "--key".into(),
                key.into(),
            ]);
            if let Some(configured) = configured {
                args.extend(["--configured".into(), configured.into()]);
            }
            if now {
                args.push("--now".into());
            }
            if let Some(directory) = directory {
                args.extend(["--directory".into(), directory.as_os_str().to_owned()]);
            }
            if let Some(arrived_at) = arrived_at {
                let seconds = arrived_at.seconds().to_string();
                args.extend(["--arrived-at".into(), seconds.into()]);
            }
            args.push("--".into());
            args.extend_from_slice(command);
        }
        Worker::FollowRun { run, output } => {
            args.extend([
                FOLLOW_RUN.into(),
                run.as_str().into(),
                "--stdout".into(),
                output.stdout.as_os_str().to_owned(),
                "--stderr".into(),
                output.stderr.as_os_str().to_owned(),
            ]);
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
            args.extend(new_session_args(agent));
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
        Worker::Gateway => args.push(GATEWAY.into()),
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
        Worker::PlaceRestoredSessions => args.extend([PLACE_SESSIONS.into(), "--restored".into()]),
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
        Worker::SpaceOverview => args.push(SPACE_OVERVIEW.into()),
        Worker::EntityDetails { space } => {
            args.push(ENTITY_DETAILS.into());
            if let Some(space) = space {
                args.extend(["--space".into(), space.to_string().into()]);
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
