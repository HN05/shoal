//! `shoal run <name>`: configured commands take the same workspace selection
//! and wrapper as arbitrary commands.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;
use std::ffi::{OsStr, OsString};

use anyhow::Result;

use shoal_protocol::{
    config::answers::{CommandDefinition, NamedCommand},
    runs::CommandKey,
    space_names::SpaceSelector,
};
use shoal_workers::execution::CommandRun;

use crate::{
    cli::{
        args::run::RunArgs,
        client,
        context::{CommandContext, Context},
        leaf::LeafCommand,
        recent,
        ui::{self, Fallback},
    },
    client::connection::CommandPaths,
    model::Workspace,
    named_commands::Commands,
    protocol::ConfigTarget,
    workspace_context::{ScopeOrder, WorkspaceContext},
};

/// Running a command passes its output through; listing them prints their
/// definitions.
impl LeafCommand for RunArgs {
    const PATH: &'static [&'static str] = &["run"];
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

/// An explicit workspace takes precedence over the current directory.
async fn listing_target(ctx: &Context, workspace: Option<SpaceSelector>) -> Result<ConfigTarget> {
    if workspace.is_some() {
        let workspace =
            ui::select_workspace(ctx, workspace, Fallback::CurrentDirectoryOnly).await?;
        return Ok(ConfigTarget::Space(workspace));
    }
    let workspaces = running_workspaces(ctx).await?;
    Ok(match current_workspace(ctx, &workspaces)? {
        Some(workspace) => ConfigTarget::Space(SpaceSelector::id(&workspace.id)),
        None => ConfigTarget::Global,
    })
}

enum Definition {
    /// The global configuration: the named or current workspace runs it, else
    /// the one picked.
    Global(Option<SpaceSelector>),
    Workspace(SpaceId),
    /// Only these other workspaces define it; the user picks one.
    Elsewhere(Vec<Workspace>),
}

/// Where `name` is defined for a run in the `named` or current workspace; an
/// unknown command when no configuration it could run from defines it.
async fn definition(ctx: &Context, name: &str, named: Option<SpaceSelector>) -> Result<Definition> {
    if command_of(ctx, ConfigTarget::Global, name).await?.is_some() {
        return Ok(Definition::Global(named));
    }
    let workspaces = running_workspaces(ctx).await?;
    if let Some(workspace) = selected_workspace(ctx, &workspaces, named.clone()).await? {
        if !defines(ctx, &workspace.id, name).await? {
            let target = ConfigTarget::Space(SpaceSelector::id(&workspace.id));
            return Err(not_configured(ctx, name, target).await);
        }
        return Ok(Definition::Workspace(workspace.id.clone()));
    }
    let defining = defining_workspaces(ctx, workspaces, name).await;
    if defining.is_empty() {
        return Err(not_configured(ctx, name, ConfigTarget::Global).await);
    }
    // The command is unknown wherever the named workspace would have run it.
    if let Some(selector) = named {
        return Err(anyhow::anyhow!("unknown workspace: {selector}").context(unknown_command(name)));
    }
    if !ctx.interactive() {
        return Err(anyhow::Error::new(ui::NoCurrentWorkspace)
            .context("repository-only commands require a current or explicit workspace")
            .context(unknown_command(name)));
    }
    Ok(Definition::Elsewhere(defining))
}

async fn running_workspaces(ctx: &Context) -> Result<Vec<Workspace>> {
    match crate::client::spaces::list(&ctx.paths, Question::Control)
        .await
        .map(shoal_protocol::model::Spaces::into_workspaces)
    {
        Err(error) if client::is_unreachable(&error) => Ok(Vec::new()),
        workspaces => workspaces,
    }
}

/// The workspace `named` selects, else the current one; `None` when it does
/// not exist or there is no current workspace.
async fn selected_workspace<'a>(
    ctx: &Context,
    workspaces: &'a [Workspace],
    named: Option<SpaceSelector>,
) -> Result<Option<&'a Workspace>> {
    let Some(selector) = named else {
        return current_workspace(ctx, workspaces);
    };
    let selector = match recent::is_previous(&selector) {
        true => SpaceSelector::Id(recent::previous(ctx).await?),
        false => selector,
    };
    let spaces: shoal_protocol::model::Spaces = (workspaces.iter().cloned())
        .map(shoal_protocol::model::Space::from)
        .collect();
    let found = spaces.find(&selector);
    Ok(found.and_then(|space| workspaces.iter().find(|known| known.id == space.id)))
}

/// The workspace of the current directory, else the caller's scope.
pub(in crate::cli) fn current_workspace<'a>(
    ctx: &Context,
    workspaces: &'a [Workspace],
) -> Result<Option<&'a Workspace>> {
    let current = ui::current_directory()?;
    let context = WorkspaceContext::from_directory(workspaces, current.as_deref());
    Ok(context.resolve(None, ctx.workspace_scoping(), ScopeOrder::AfterDirectory))
}

async fn defines(ctx: &Context, workspace: &SpaceId, name: &str) -> Result<bool> {
    let target = ConfigTarget::Space(SpaceSelector::id(workspace));
    Ok(command_of(ctx, target, name).await?.is_some())
}

/// The command `name` runs under `target`'s settings, as the daemon
/// resolves them.
async fn command_of(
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

/// Run `name` once the daemon admits it by its memory, at once with `now`.
pub(crate) async fn run(
    ctx: &Context,
    name: &str,
    workspace: Option<SpaceSelector>,
    now: bool,
    args: Vec<OsString>,
) -> Result<i32> {
    let definition = definition(ctx, name, workspace).await?;
    run_defined(ctx, name, definition, now, args).await
}

async fn run_defined(
    ctx: &Context,
    name: &str,
    definition: Definition,
    now: bool,
    args: Vec<OsString>,
) -> Result<i32> {
    let running = super::exec::running();
    let workspace = match definition {
        Definition::Global(named) => {
            ui::select_workspace(ctx, named, Fallback::CurrentDirectory(&running)).await?
        }
        Definition::Workspace(workspace) => SpaceSelector::Id(workspace),
        Definition::Elsewhere(defining) => {
            SpaceSelector::Id(ui::pick_workspace(ctx, defining, "workspace", &running).await?)
        }
    };
    ui::record_workspace(ctx, &workspace).await;
    let target = ConfigTarget::Space(workspace.clone());
    let argv = (command_of(ctx, target, name).await?).ok_or_else(|| unknown_command(name))?;
    let inspection = crate::client::workspaces::inspect(workspace)
        .send(&ctx.paths)
        .await?;
    let commands = Commands::from([(name.to_owned(), argv)]);
    let command = expand(&ctx.paths, &commands, name, &inspection.workspace, args).await?;
    let run = CommandRun {
        key: CommandKey::Named(name.to_owned()),
        now,
    };
    shoal_workers::execution::run_command(
        ctx.caller(),
        SpaceSelector::Id(inspection.workspace.id),
        command,
        Some(run),
    )
    .await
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
    anyhow::anyhow!(
        "unknown command {name:?} in the current context; `shoal run` lists the configured commands"
    )
}
