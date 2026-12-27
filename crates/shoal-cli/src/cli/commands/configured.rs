use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;
use std::ffi::{OsStr, OsString};

use anyhow::Result;

use shoal_protocol::{
    config::answers::{CommandDefinition, NamedCommand},
    model::WorktreeRef,
    runs::{CommandKey, Configured},
    space_names::SpaceSelector,
};
use shoal_workers::execution::CommandRun;

use crate::{
    cli::{
        args::run::RunArgs,
        context::{CommandContext, Context},
        leaf::{Effect, LeafCommand},
        ui,
    },
    client::connection::CommandPaths,
    model::Workspace,
    named_commands::Commands,
    protocol::ConfigTarget,
};

/// Running a command passes its output through; listing them prints their
/// definitions.
impl LeafCommand for RunArgs {
    const PATH: &'static [&'static str] = &["run"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<CommandDefinition>;
}

pub(super) async fn list(
    ctx: &CommandContext<RunArgs>,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let target = listing_target(ctx, workspace).await?;
    let definitions = crate::client::config::commands(&ctx.paths, target).await?;
    ctx.show(definitions, |definitions| {
        for command in definitions {
            outln!(
                "{} = {} ({})",
                command.name,
                serde_json::to_string(&command.argv).expect("serialize command argv"),
                command.layer,
            );
        }
    })?;
    Ok(0)
}

async fn listing_target(ctx: &Context, workspace: Option<SpaceSelector>) -> Result<ConfigTarget> {
    match ui::worktree_target(ctx, workspace).await? {
        Some(target) => {
            let workspace = target.workspace;
            ui::record_workspace(ctx, &workspace).await;
            Ok(ConfigTarget::Space(workspace))
        }
        None => Ok(ConfigTarget::Global),
    }
}

async fn pick_command(ctx: &Context, name: &str) -> Result<SpaceSelector> {
    let running = super::exec::running();
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Read).await?;
    let defining = defining_workspaces(ctx, spaces.into_workspaces(), name).await;
    if defining.is_empty() && command_of(ctx, ConfigTarget::Global, name).await?.is_none() {
        return Err(not_configured(ctx, name, ConfigTarget::Global).await);
    }
    ui::require_argument(ctx, "workspace", "workspace")?;
    Ok(SpaceSelector::Id(
        ui::pick_workspace(ctx, defining, "workspace", &running).await?,
    ))
}

async fn defines(ctx: &Context, workspace: &SpaceId, name: &str) -> Result<bool> {
    let target = ConfigTarget::Space(SpaceSelector::id(workspace));
    Ok(command_of(ctx, target, name).await?.is_some())
}

pub(super) async fn command_of(
    ctx: &Context,
    target: ConfigTarget,
    name: &str,
) -> Result<Option<Vec<String>>> {
    let named = crate::client::config::named_command(&ctx.paths, target, name.to_owned());
    Ok(match named.await? {
        NamedCommand::Command { argv } => Some(argv),
        NamedCommand::Agent | NamedCommand::Unknown => None,
    })
}

async fn defining_workspaces(
    ctx: &Context,
    workspaces: Vec<Workspace>,
    name: &str,
) -> Vec<Workspace> {
    let mut defining = Vec::new();
    for workspace in workspaces {
        // A workspace whose configuration cannot load does not define it.
        if defines(ctx, &workspace.id, name).await.unwrap_or(false) {
            defining.push(workspace);
        }
    }
    defining
}

/// Run `name` once the daemon admits it by its memory, at once with `now`,
/// in this process with `attached`.
pub(crate) async fn run(
    ctx: &Context,
    name: &str,
    workspace: Option<SpaceSelector>,
    (now, attached): (bool, bool),
    args: Vec<OsString>,
) -> Result<i32> {
    let selected = match ui::worktree_target(ctx, workspace).await? {
        Some(target) => target,
        None => ui::WorktreeTarget::named(pick_command(ctx, name).await?),
    };
    let inspection = crate::client::workspaces::inspect(selected.workspace.clone())
        .send(&ctx.paths)
        .await?;
    let target = ConfigTarget::Space(SpaceSelector::id(&inspection.workspace.id));
    let Some(argv) = command_of(ctx, target.clone(), name).await? else {
        return Err(not_configured(ctx, name, target).await);
    };
    selected.confirm(ctx, "Run the configured command")?;
    ui::record_workspace(ctx, &selected.workspace).await;
    let configured = Configured {
        definition: argv.clone(),
        forwarded_arguments: !args.is_empty(),
    };
    let commands = Commands::from([(name.to_owned(), argv)]);
    let command = expand(&ctx.paths, &commands, name, &inspection.workspace, args).await?;
    let run = CommandRun {
        key: CommandKey::Named(name.to_owned()),
        configured: Some(configured),
        directory: None,
        now,
    };
    shoal_workers::handed_runs::run_command(
        ctx.caller(),
        SpaceSelector::Id(inspection.workspace.id),
        command,
        (run, attached),
    )
    .await
}

/// [`run`] in `worktree`, which `space` has access to, with the
/// placeholders of that worktree.
pub(crate) async fn run_in_worktree(
    ctx: &Context,
    name: &str,
    (space, worktree): (SpaceSelector, &WorktreeRef),
    (now, attached): (bool, bool),
    args: Vec<OsString>,
) -> Result<i32> {
    let target = ConfigTarget::Space(space.clone());
    let Some(argv) = command_of(ctx, target.clone(), name).await? else {
        return Err(not_configured(ctx, name, target).await);
    };
    let configured = Configured {
        definition: argv.clone(),
        forwarded_arguments: !args.is_empty(),
    };
    let command = crate::named_commands::expand_in_worktree(name, &argv, worktree, args)?;
    let run = CommandRun {
        key: CommandKey::Named(name.to_owned()),
        configured: Some(configured),
        directory: None,
        now,
    };
    shoal_workers::handed_runs::run_command(ctx.caller(), space, command, (run, attached)).await
}

async fn expand(
    paths: &CommandPaths,
    commands: &Commands,
    name: &str,
    workspace: &Workspace,
    args: Vec<OsString>,
) -> Result<Vec<OsString>> {
    shoal_workers::homes::expand(
        paths,
        workspace.into(),
        commands,
        name,
        args,
        &[("{prompt}", OsStr::new(""))],
    )
    .await
}

/// The error for `name`, which no configuration it could run from defines
/// as a command: for the name of an agent `target`'s settings know, how to
/// start that agent, else [`unknown_command`].
async fn not_configured(ctx: &Context, name: &str, target: ConfigTarget) -> anyhow::Error {
    let named = crate::client::config::named_command(&ctx.paths, target, name.to_owned());
    if let Ok(NamedCommand::Agent) = named.await {
        return anyhow::anyhow!(
            "{name} is an agent, not a configured command; start it with `shoal start --in [workspace] -a {name}`"
        );
    }
    unknown_command(name)
}

fn unknown_command(name: &str) -> anyhow::Error {
    anyhow::anyhow!("unknown command {name:?}. Run `shoal run` to list available commands")
}
