use std::ffi::OsStr;

use anyhow::{Context as _, Result, ensure};

use super::{Launch, added, agent_integration, agent_off, detached, launch_proxy, model_args};
use crate::{
    agent::{Agent, ModelChoice},
    config::Effective,
    env::Environment,
    model::ModeSpace,
    named_commands::Commands,
    protocol::operations::{LaunchRequest, QueuedLaunch},
    tools::ensure_program,
};

pub fn ensure_available(name: &Agent, settings: &Effective, env: &Environment) -> Result<()> {
    ensure_known(name, settings)?;
    ensure_installed(name, settings, env)
}

/// Refuse an agent that cannot run under `settings` wherever it runs: one
/// that is off, or that no command starts. Whether its programs are
/// installed depends on the process that starts it.
pub fn ensure_known(name: &Agent, settings: &Effective) -> Result<()> {
    if let Some(reason) = agent_off(settings, name) {
        anyhow::bail!("cannot start {name}: {reason}");
    }
    launch_proxy(settings, name)?;
    programs(name, &settings.launchers, None).with_context(|| unknown(name))?;
    Ok(())
}

/// Refuse an agent whose programs are missing on `search_path`, that of
/// the process that runs it, such as a caller whose environment a launch
/// carries. `launcher` is the program of the session host it runs in.
pub fn ensure_installed_on(
    name: &Agent,
    settings: &Effective,
    launcher: Option<&'static str>,
    search_path: &OsStr,
) -> Result<()> {
    let programs = programs(name, &settings.launchers, launcher).with_context(|| unknown(name))?;
    for program in programs {
        ensure!(
            crate::tools::program_available(program, search_path),
            "cannot start {name}: {program} is not installed or not on PATH"
        );
    }
    Ok(())
}

fn unknown(name: &Agent) -> String {
    format!("unknown agent {name:?}; set [agents.{name}] command in Shoal config")
}

fn ensure_installed(name: &Agent, settings: &Effective, env: &Environment) -> Result<()> {
    let launcher = crate::terminal::launcher_program(settings, env);
    let programs = programs(name, &settings.launchers, launcher).with_context(|| unknown(name))?;
    for program in programs {
        ensure_program(name.name(), program)?;
    }
    Ok(())
}

/// The executables an agent starts; `None` when it has no launcher. A
/// terminal agent also starts `launcher`, its session host's program.
pub(crate) fn programs<'a>(
    name: &Agent,
    commands: &'a Commands,
    launcher: Option<&'static str>,
) -> Option<Vec<&'a str>> {
    if let Some(programs) = added(name).and_then(|added| added.integration.programs()) {
        return Some(programs);
    }
    commands
        .get(name.name())
        .and_then(|argv| argv.first())
        .map(|program| {
            let mut programs = vec![program.as_str()];
            programs.extend(launcher);
            programs
        })
}

/// Refuse agent `name` when it cannot start from a fork of a session: it
/// has no arguments for one, or an app runs it apart from any terminal.
pub fn ensure_forks(settings: &Effective, name: &Agent) -> Result<()> {
    match agent_integration(settings, name).launch() {
        Launch::App(app) => anyhow::bail!(
            "cannot fork a session of {name}: {} cannot start one from a fork",
            app.name()
        ),
        Launch::Acp => anyhow::bail!(
            "cannot fork a session of {name}: Shoal does not fork sessions over the Agent \
             Client Protocol"
        ),
        Launch::Terminal => {}
    }
    ensure!(
        settings.launch(name).arguments.fork.is_some(),
        "cannot fork a session of {name}: configure [agents.{name}] fork"
    );
    Ok(())
}

/// The model and effort a launch of agent `name` runs with, as
/// [`Effective::model`] resolves them, with what it leaves to the tool taken
/// from the configuration of the agent an app it runs in starts.
pub fn resolve_model(settings: &Effective, name: &Agent, requested: ModelChoice) -> ModelChoice {
    let model = settings.model(name, requested);
    let started = (agent_integration(settings, name).launch().app())
        .and_then(|app| settings.tools.get(app.agent().name()));
    match started {
        Some(tool) => model.or(tool.model.clone()),
        None => model,
    }
}

/// Refuse agent `name` with `model` before anything starts when its launch
/// cannot pass the values on: through its own templates, or those of the
/// agent an app it runs in starts.
pub fn check_model(settings: &Effective, name: &Agent, model: &ModelChoice) -> Result<()> {
    match agent_integration(settings, name).launch().app() {
        Some(app) => detached::model_args(app, settings, name, model).map(drop),
        None => model_args(settings, name, model).map(drop),
    }
}

pub fn check_queued_launch(
    launch: &QueuedLaunch,
    (settings, env): (&Effective, &Environment),
    space: ModeSpace,
) -> Result<()> {
    let mode = (launch.mode.clone()).unwrap_or(crate::config::modes::ModeName::DEFAULT);
    crate::config::modes::resolve(&settings.modes, &mode, space)?;
    let agent = &launch.agent;
    ensure_available(agent, settings, env)?;
    if launch.fork.is_some() {
        ensure_forks(settings, agent)?;
    }
    let model = resolve_model(settings, agent, launch.model.clone());
    check_model(settings, agent, &model)
}

pub const NO_AGENT: &str = "no agent selected; pass --agent or set agent.default in the repository or global config, or make a workspace without an agent with shoal create";

fn named_or_default(settings: &Effective, agent: Option<Agent>) -> Option<Agent> {
    agent.or_else(|| settings.agent.default.clone())
}

pub(crate) fn named_agent(
    settings: &Effective,
    agent: Option<Agent>,
    env: &Environment,
) -> Result<Option<Agent>> {
    let Some(agent) = named_or_default(settings, agent) else {
        return Ok(None);
    };
    ensure_available(&agent, settings, env)?;
    Ok(Some(agent))
}

pub fn checked_agent(
    (settings, env): (&Effective, &Environment),
    agent: Option<Agent>,
    model: &ModelChoice,
) -> Result<Option<Agent>> {
    let agent = named_agent(settings, agent, env)?;
    if let Some(agent) = &agent {
        check_model(
            settings,
            agent,
            &resolve_model(settings, agent, model.clone()),
        )?;
    }
    Ok(agent)
}

pub fn resolve_launch(
    request: LaunchRequest,
    (settings, env): (&Effective, &Environment),
    space: ModeSpace,
) -> Result<QueuedLaunch> {
    let agent = named_or_default(settings, request.agent.clone()).context(NO_AGENT)?;
    let launch = request.run_by(agent);
    check_queued_launch(&launch, (settings, env), space)?;
    Ok(launch)
}

#[cfg(test)]
mod tests;
