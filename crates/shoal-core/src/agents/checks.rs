use std::ffi::OsStr;

use anyhow::{Context as _, Result, ensure};

use super::{Launch, added, agent_integration, agent_off, detached, launch_proxy, model_args};
use crate::{
    agent::{Agent, ModelChoice},
    agent_tiers::avoidable_parent,
    config::Effective,
    named_commands::Commands,
    protocol::operations::{LaunchRequest, QueuedLaunch},
    tools::ensure_program,
};

/// Refuse an agent this process cannot start under `settings`. `launcher`
/// is the program of the session host its terminal keeps agents in.
pub fn ensure_available(
    name: &Agent,
    settings: &Effective,
    launcher: Option<&'static str>,
) -> Result<()> {
    ensure_known(name, settings)?;
    ensure_installed(name, settings, launcher)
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
    format!("unknown agent {name:?}; set [agents.profiles.{name}] command in Shoal config")
}

fn ensure_installed(
    name: &Agent,
    settings: &Effective,
    launcher: Option<&'static str>,
) -> Result<()> {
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
/// Whether an agent served over ACP forks depends on what it advertises,
/// which its launch checks.
pub fn ensure_forks(settings: &Effective, name: &Agent) -> Result<()> {
    match agent_integration(settings, name).launch() {
        Launch::App(app) => anyhow::bail!(
            "cannot fork a session of {name}: {} cannot start one from a fork",
            app.name()
        ),
        Launch::Acp => return Ok(()),
        Launch::Terminal => {}
    }
    ensure!(
        settings.launch(name).arguments.fork.is_some(),
        "cannot fork a session of {name}: configure [agents.profiles.{name}] fork"
    );
    Ok(())
}

/// The model and effort a launch of agent `name` runs with, as
/// [`Effective::model`] resolves them, with what it leaves to the tool taken
/// from the configuration of the agent an app it runs in starts.
pub fn resolve_model(settings: &Effective, name: &Agent, requested: ModelChoice) -> ModelChoice {
    let model = settings.model(name, requested);
    let Some(app) = agent_integration(settings, name).launch().app() else {
        return model;
    };
    if app.takes_agent_args() {
        settings.model(&app.agent(), model)
    } else {
        let configured = settings
            .tools
            .get(app.agent().name())
            .map(|tool| tool.model.clone());
        model.or(configured.unwrap_or_default())
    }
}

/// Refuse agent `name` with `model` before anything starts when its launch
/// cannot pass the values on: through its own templates, or those of the
/// agent an app it runs in starts. An agent served over ACP takes them as
/// its session's options, which its launch checks.
pub fn check_model(settings: &Effective, name: &Agent, model: &ModelChoice) -> Result<()> {
    match agent_integration(settings, name).launch() {
        Launch::App(app) => detached::model_args(app, settings, name, model).map(drop),
        Launch::Acp => Ok(()),
        Launch::Terminal => model_args(settings, name, model).map(drop),
    }
}

pub fn check_queued_launch(
    launch: &QueuedLaunch,
    (settings, launcher): (&Effective, Option<&'static str>),
) -> Result<()> {
    let mode = (launch.mode.clone()).unwrap_or(crate::config::modes::ModeName::DEFAULT);
    crate::config::modes::get(&settings.modes, &mode)?;
    let agent = &launch.agent;
    ensure_available(agent, settings, launcher)?;
    if launch.fork.is_some() {
        ensure_forks(settings, agent)?;
    }
    let model = resolve_model(settings, agent, launch.model.clone());
    check_model(settings, agent, &model)
}

pub const NO_AGENT: &str = "no agent selected; pass --agent or set agents.ranking or agents.default in the repository or global config";

/// The launch `request` asks for under `settings`: run by the agent it
/// names, else by the first profile of its space's agent tiers that can
/// run it, which the queue chooses again before it starts. `parent` is the
/// agent of the space above.
pub fn resolve_launch(
    request: LaunchRequest,
    parent: Option<&Agent>,
    (settings, launcher): (&Effective, Option<&'static str>),
) -> Result<QueuedLaunch> {
    if let Some(agent) = request.agent.clone() {
        let launch = request.run_by(agent);
        check_queued_launch(&launch, (settings, launcher))?;
        return Ok(launch);
    }
    let mode = (request.mode.clone()).unwrap_or(crate::config::modes::ModeName::DEFAULT);
    let parent = avoidable_parent(parent, request.model.model.as_deref());
    let tiers = (settings.agent_choice(&mode, &request.agent_settings, parent)).tiers;
    let mut refusals = (tiers.agents()).map(|agent| {
        let launch = request.clone().run_by(agent.clone());
        check_queued_launch(&launch, (settings, launcher)).map(|()| launch)
    });
    let first = refusals.next().context(NO_AGENT)?;
    first.or_else(|refused| refusals.find_map(Result::ok).ok_or(refused))
}

#[cfg(test)]
mod tests;
