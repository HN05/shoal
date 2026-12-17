use anyhow::{Context as _, Result};

use crate::cli::args::space_arg::{ItemSpace, SpaceArg};
use crate::cli::{
    Command, agents,
    args::{
        create::{CreateCommand, StartArgs},
        run::RunArgs,
        space::{DesktopApp, OpenArgs, SpaceCommand},
    },
    context::Context,
    ui,
};
use shoal_protocol::{protocol::ConfigTarget, space_names::SpaceSelector};

#[derive(Clone)]
enum ExecuteChoice {
    /// An agent, started as the workspace's worker here, as
    /// `shoal start --in <workspace> --mode worker --agent <name> --here`.
    Agent(crate::agent::Agent),
    App(DesktopApp),
    Shell,
}

const APPS: [(&str, DesktopApp); 3] = [
    ("claude app", DesktopApp::Claude),
    ("codex app", DesktopApp::Codex),
    ("t3", DesktopApp::T3),
];

pub(super) async fn execute_command(
    ctx: &Context,
    workspace: Option<SpaceSelector>,
) -> Result<Command> {
    let target = workspace
        .clone()
        .context("select a workspace to execute in")?;
    let search_path = crate::env::inherited_path();
    let target = ConfigTarget::Space(target);
    let agents = crate::client::config::installed_agents(&ctx.paths, target, search_path).await?;
    let agents =
        (agents.into_iter()).map(|agent| (ExecuteChoice::Agent(agent.clone()), agent.into()));
    let apps = APPS
        .into_iter()
        .filter(|(_, app)| agents::app(*app).available(search_path))
        .map(|(label, app)| (ExecuteChoice::App(app), label.to_owned()));
    let choices: Vec<_> = agents
        .chain(apps)
        .chain([(ExecuteChoice::Shell, "custom shell command".into())])
        .collect();
    let choices: Vec<_> = choices
        .iter()
        .map(|(choice, label)| (choice.clone(), label.as_str()))
        .collect();
    let choice = ui::pick_choice(ctx, "Execute> ", &choices)?;
    Ok(match choice {
        ExecuteChoice::Agent(name) => Command::Create(CreateCommand::Start(Box::new(StartArgs {
            in_workspace: Some(workspace),
            mode: Some(crate::config::modes::ModeName::DEFAULT),
            agent: Some(name),
            here: true,
            ..Default::default()
        }))),
        ExecuteChoice::App(app) => Command::Space(SpaceCommand::Open(OpenArgs {
            space: workspace.map(SpaceArg::from),
            by_item: ItemSpace::default(),
            app: Some(app),
            args: vec![],
        })),
        ExecuteChoice::Shell => Command::Run(RunArgs {
            name: None,
            workspace: workspace.map(SpaceArg::from),
            by_item: ItemSpace::default(),
            now: false,
            attached: true,
            args: vec![
                "sh".into(),
                "-c".into(),
                ui::input(ctx, "Shell command")?.into(),
            ],
        }),
    })
}
