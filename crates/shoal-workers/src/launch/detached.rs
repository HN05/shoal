use crate::paths::StateFiles;
use crate::{client::output::starts::Started, report::Report};
use shoal_refs::BranchName;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::Result;
use futures_util::future::BoxFuture;

use super::Launch;
use shoal_core::execution::{self, DetachedExecution, DetachedLaunch};

use crate::{
    agent::{Agent, ModelChoice},
    agents::{
        AgentHome, Integration,
        detached::{App, Delivered, Prepared, Session, model_args},
    },
    caller::Caller,
    config::Effective,
    model::Space,
    paths::Paths,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::protocol::{DetachedRun, Launched};

/// The CLI returns once the launch is recorded; the session's output goes to a
/// log under Shoal's state.
pub(super) async fn start(
    caller: Caller<'_>,
    report: &impl Report<Started>,
    integration: &dyn Integration,
    app: &dyn App,
    launch: Launch,
) -> Result<i32> {
    let Launch {
        name,
        space,
        settings,
        instructions,
        prompt,
        args,
        model,
        mode,
        narrowing,
        new_session,
        replaces,
        ..
    } = launch;
    let launcher = crate::terminal::launcher_program(&settings, caller.env);
    crate::agents::ensure_available(&name, &settings, launcher)?;
    let home = space.home()?;
    let model_args = model_args(app, &settings, &name, &model)?;
    let added = added_dirs(caller, app, &settings, home).await;
    let directories = crate::agents::add_dir_args(&settings, &app.agent(), &added);
    let directories = [model_args, directories].concat();
    let new_session = super::new_session(new_session, prompt.is_some());
    let (prompt, args) = session_input(app, &settings, instructions, directories, prompt, args);
    if let Some(trust) = integration.trust_file() {
        super::trust::space(trust, caller, &space, &Default::default(), &added).await;
    }
    let files = session_files(caller.paths, home.id(), &name);
    let session = Session {
        paths: caller.paths,
        inherited: caller.env,
        http: caller.http,
        directory: home.path(),
        branch: match home {
            AgentHome::Workspace(workspace) => workspace.branch().map(BranchName::as_str),
            AgentHome::Chat { .. } => None,
        },
        prompt,
        args,
    };
    let prepared = with_effort(app.prepare(session).await?, app, &settings, &model);
    let agent = shoal_protocol::executions::TrackedAgent {
        name: app.execution_agent(),
        model,
        mode,
        narrowing,
        new_session,
    };
    let (execution, prepared) = launch_session(
        caller,
        (&agent, &replaces),
        &execution_space(home),
        &files,
        prepared,
        app.not_inherited(),
    )
    .await?;
    let (launch, delivered) = deliver_first_message(execution, prepared).await?;
    report_session(report, app, home, &launch, delivered)?;
    Ok(0)
}

pub(super) fn execution_space(home: AgentHome<'_>) -> crate::model::ExecutionSpace {
    match home {
        AgentHome::Workspace(workspace) => workspace.into(),
        AgentHome::Chat { chat, .. } => chat.into(),
    }
}

/// The session takes the saved agents and commands of the executions it
/// `restores` as it starts, and leaves out the variables of this process its
/// app must not inherit. A session that cannot start discards its preparation.
async fn launch_session(
    caller: Caller<'_>,
    (agent, restores): (
        &shoal_protocol::executions::TrackedAgent,
        &[shoal_ids::execution_ids::ExecutionId],
    ),
    space: &crate::model::ExecutionSpace,
    files: &Path,
    prepared: Box<dyn Prepared>,
    not_inherited: &[&str],
) -> Result<(DetachedExecution, Box<dyn Prepared>)> {
    let env = prepared.env();
    let wrapper = execution::Wrapper {
        clear: not_inherited,
        env: &env,
        queue_entry: caller.launch.queue_entry.as_ref(),
        job: false,
        jobserver: None,
        engine: None,
        restores,
        acp: None,
    };
    let launched = execution::launch_detached(
        caller.paths,
        space,
        files.with_extension(crate::paths::SESSION_LOG),
        prepared.command(),
        &wrapper,
        Some(agent),
    )
    .await;
    match launched {
        Ok(execution) => Ok((execution, prepared)),
        Err(error) => {
            prepared.discard().await;
            Err(error)
        }
    }
}

/// A session that does not receive it is no working launch: it is stopped and
/// its preparation discarded, and the launch fails with the reason.
async fn deliver_first_message(
    execution: DetachedExecution,
    prepared: Box<dyn Prepared>,
) -> Result<(DetachedLaunch, Delivered)> {
    let undelivered = match prepared.deliver().await {
        Ok(delivered) => return Ok((execution.detach(), delivered)),
        Err(error) => error,
    };
    if let Err(error) = execution.interrupt().await {
        eprintln!(
            "warning: could not stop the session that did not receive its first message: {error:#}"
        );
    }
    prepared.discard().await;
    Err(undelivered)
}

fn report_session(
    report: &impl Report<Started>,
    app: &dyn App,
    home: AgentHome<'_>,
    launch: &DetachedLaunch,
    delivered: Delivered,
) -> Result<()> {
    let space: Space = match home {
        AgentHome::Workspace(workspace) => workspace.clone().into(),
        AgentHome::Chat { chat, .. } => chat.clone(),
    };
    let name = space.name.clone();
    let launched = Launched {
        space: Box::new(space),
        entry: None,
        warnings: Vec::new(),
        start: shoal_protocol::protocol::Started::Detached(DetachedRun {
            execution_id: launch.execution_id.clone(),
            pid: launch.pid,
            log: launch.log.clone(),
            delivery: delivered.fields,
        }),
        machine: None,
        placement: None,
    };
    let message = format!(
        "Started {} {} session in {} (execution {}, pid {}); open it in {}\nOutput: {}{}",
        app.name(),
        app.agent(),
        name,
        launch.execution_id,
        launch.pid,
        app.place(),
        launch.log.display(),
        delivered.note,
    );
    report.report(&message, launched.into())
}

/// The directory is named after the time the session starts.
pub(super) fn session_files(paths: &Paths, space: &SpaceId, name: &Agent) -> PathBuf {
    let stamp_millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();
    paths
        .space_state(space)
        .join(format!("{name}-{stamp_millis}"))
}

/// The session runs without Shoal's hooks.
fn session_input(
    app: &dyn App,
    settings: &Effective,
    instructions: String,
    directories: Vec<OsString>,
    prompt: Option<String>,
    args: Vec<OsString>,
) -> (Option<String>, Vec<OsString>) {
    let instruction_args = instruction_args(app, settings, &instructions);
    let (instruction_args, prompt) =
        super::tracked::separate_instructions(instruction_args, instructions, prompt);
    let prompt = Some(prompt).filter(|prompt| !prompt.is_empty());
    let args = instruction_args
        .into_iter()
        .chain(directories)
        .chain(args)
        .collect();
    (prompt, args)
}

/// The variable overrides the agent's effort argument.
fn with_effort(
    prepared: Box<dyn Prepared>,
    app: &dyn App,
    settings: &Effective,
    model: &ModelChoice,
) -> Box<dyn Prepared> {
    let variable = app
        .takes_agent_args()
        .then(|| settings.launch(&app.agent()).effort_environment(model))
        .flatten();
    match variable {
        Some(variable) => Box::new(WithEnv {
            prepared,
            env: vec![variable],
        }),
        None => prepared,
    }
}

struct WithEnv {
    prepared: Box<dyn Prepared>,
    env: Vec<(&'static str, String)>,
}

impl Prepared for WithEnv {
    fn command(&self) -> Vec<OsString> {
        self.prepared.command()
    }

    fn env(&self) -> Vec<(&'static str, String)> {
        [self.prepared.env(), self.env.clone()].concat()
    }

    fn discard(self: Box<Self>) -> BoxFuture<'static, ()> {
        self.prepared.discard()
    }

    fn deliver(&self) -> BoxFuture<'_, Result<Delivered>> {
        self.prepared.deliver()
    }
}

fn instruction_args(
    app: &dyn App,
    settings: &Effective,
    instructions: &str,
) -> Option<Vec<OsString>> {
    settings
        .launch(&app.agent())
        .arguments
        .instruction_args(instructions)
        .filter(|_| app.takes_agent_args())
}

pub(super) fn takes_instructions(app: &dyn App, settings: &Effective) -> bool {
    instruction_args(app, settings, "").is_some()
}

async fn added_dirs(
    caller: Caller<'_>,
    app: &dyn App,
    settings: &Effective,
    home: AgentHome<'_>,
) -> Vec<PathBuf> {
    match app.takes_agent_args() {
        true => crate::homes::dirs(caller.paths, home, settings, &app.agent()).await,
        false => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
