use std::ffi::{OsStr, OsString};

use anyhow::Result;

use super::Launch;
use crate::{
    agent::Agent,
    agents::{Integration, ensure_available},
    caller::Caller,
    config::Effective,
    hosting,
};
use shoal_protocol::space_names::SpaceSelector;

/// In a session this terminal attaches to where the terminal keeps agents in
/// sessions.
pub(super) async fn tracked(
    caller: Caller<'_>,
    integration: &dyn Integration,
    launch: Launch,
) -> Result<i32> {
    let launcher = crate::terminal::launcher_program(&launch.settings, caller.env);
    ensure_available(&launch.name, &launch.settings, launcher)?;
    let model_args = crate::agents::model_args(&launch.settings, &launch.name, &launch.model)?;
    if let Some(trust) = integration.trust_file() {
        let (home, settings) = (launch.space.home(), &launch.settings);
        super::trust_tracked(caller, trust, home, settings, &launch.name).await;
    }
    let (command, prompted) = command(caller, &launch, model_args).await?;
    let Launch {
        name,
        space: records,
        settings,
        replaces,
        model,
        mode,
        narrowing,
        new_session,
        ..
    } = launch;
    let agent = shoal_protocol::executions::TrackedAgent {
        name,
        model,
        mode,
        narrowing,
        new_session: super::new_session(new_session, prompted),
    };
    let space = hosting::AgentSpace::of_home(records.home());
    if let Some(code) = hosting::run_agent(
        caller,
        &settings,
        &space,
        &agent,
        (&replaces, false),
        &command,
    )
    .await?
    {
        return Ok(code);
    }
    hosting::label_current(caller, space.owner()).await?;
    let selector = SpaceSelector::id(space.owner().id());
    if replaces.is_empty() {
        return crate::execution::run(caller, selector, command, Some(agent)).await;
    }
    let records = (replaces, None);
    crate::execution::run_recovery(caller, selector, command, agent, records).await
}

/// The agent's command, and whether it opens with a prompt.
async fn command(
    caller: Caller<'_>,
    launch: &Launch,
    model_args: Vec<OsString>,
) -> Result<(Vec<OsString>, bool)> {
    let Launch {
        name,
        space,
        settings,
        instructions,
        prompt,
        args,
        fork,
        ..
    } = launch;
    let home = space.home();
    let space_args = crate::homes::args(caller.paths, home, settings, name).await?;
    let (args, prompt) = input(
        settings,
        name,
        instructions.clone(),
        prompt.clone(),
        [model_args, space_args].concat(),
        args.clone(),
    );
    let args = fork.iter().cloned().chain(args).collect();
    let command = crate::homes::expand(
        caller.paths,
        home.space,
        &settings.launchers,
        name.name(),
        args,
        &[("{prompt}", OsStr::new(&prompt))],
    )
    .await?;
    Ok((command, !prompt.is_empty()))
}

/// The prompt leads `args` when the command has no `{prompt}`.
fn input(
    settings: &Effective,
    name: &Agent,
    instructions: String,
    prompt: Option<String>,
    hooks: Vec<OsString>,
    mut args: Vec<OsString>,
) -> (Vec<OsString>, String) {
    let instruction_args = settings
        .launch(name)
        .arguments
        .instruction_args(&instructions);
    let (instruction_args, prompt) = separate_instructions(instruction_args, instructions, prompt);
    let takes_prompt = settings
        .launchers
        .get(name.name())
        .is_some_and(|argv| argv.iter().any(|arg| arg.contains("{prompt}")));
    if !prompt.is_empty() && !takes_prompt {
        args.insert(0, prompt.clone().into());
    }
    let args = instruction_args
        .into_iter()
        .chain(hooks)
        .chain(args)
        .collect();
    (args, prompt)
}

/// An agent without `instruction_args` gets them ahead of its prompt.
pub(super) fn separate_instructions(
    instruction_args: Option<Vec<OsString>>,
    instructions: String,
    prompt: Option<String>,
) -> (Vec<OsString>, String) {
    let prompt = prompt.unwrap_or_default();
    match instruction_args {
        Some(instruction_args) => (instruction_args, prompt),
        None => (
            Vec::new(),
            [instructions, prompt]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n"),
        ),
    }
}
