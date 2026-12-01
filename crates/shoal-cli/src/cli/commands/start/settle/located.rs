//! The launch a start's arguments ask for, made where the start is made.
use crate::cli::ui::Acting;
use std::ffi::OsString;

use anyhow::Result;
use shoal_ids::{agent_session_ids::AgentSessionId, space_ids::SpaceId};
use shoal_protocol::launches::Launch;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    agent::Agent,
    cli::{
        args::create::StartArgs,
        commands::{copies, repositories},
        context::Context,
        ui::{self, Fallback},
    },
    model::AgentSession,
};

pub(super) async fn launch(ctx: &Context, args: &StartArgs) -> Result<Launch> {
    let mut launch = args.launch();
    if let Some(parent) = &launch.parent {
        launch.parent = Some(SpaceSelector::Id(space_id(ctx, parent).await?));
    }
    if let Some(workspace) = args.in_workspace.clone() {
        let starting = starting();
        let selected = ui::select_workspace(ctx, workspace, Fallback::CurrentDirectory(&starting));
        let selected = selected.await?;
        launch.in_workspace = Some(Some(selected).into());
    }
    let copied = copies::source(ctx, args.copy.clone()).await?;
    if let Some(copied) = &copied {
        copied.copy_into(&mut launch)?;
    }
    if args.fork {
        let copied = copied.map(|copy| copy.source.workspace);
        forked_into(ctx, &mut launch, copied).await?;
    }
    launch.task = launch_args(args.args.clone())?;
    launch.path = (launch.path.take())
        .map(|path| repositories::absolute(ctx, path))
        .transpose()?;
    made_here(&mut launch)?;
    launch.env = Some(crate::terminal::start_environment());
    launch.setup_env = Some(crate::env::without_secrets());
    Ok(launch)
}

/// What only this process holds of where `launch` is made: its directory,
/// and the chat it runs in, which a new space goes below; a start in an
/// existing workspace creates none.
pub(super) fn made_here(launch: &mut Launch) -> Result<()> {
    if launch.in_workspace.is_none() {
        launch.parent = (launch.parent.take()).or(crate::env::own_chat().map(SpaceSelector::Id));
    }
    launch.directory = ui::current_directory()?;
    Ok(())
}

/// Agent arguments as a queued launch carries them, refusing one that is
/// not UTF-8.
pub(in crate::cli::commands) fn launch_args(args: Vec<OsString>) -> Result<Vec<String>> {
    (args.into_iter())
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| anyhow::anyhow!("agent argument {arg:?} is not UTF-8"))
        })
        .collect()
}

async fn space_id(ctx: &Context, selector: &SpaceSelector) -> Result<SpaceId> {
    let located = crate::client::spaces::locate(&ctx.paths, selector.clone()).await?;
    Ok(located.id().clone())
}

/// The `copied` workspace's agent, else the agent of the existing workspace
/// `launch` starts in, else the parent's, which the start then goes below.
async fn forked_into(
    ctx: &Context,
    launch: &mut Launch,
    copied: Option<SpaceSelector>,
) -> Result<()> {
    let in_workspace = (launch.in_workspace.as_ref()).and_then(|choice| choice.named().cloned());
    let (space, keeps_parent) = match (copied, in_workspace) {
        (Some(copied), _) => (Some(copied), true),
        (None, Some(_)) => (None, true),
        (None, None) => (launch.parent.clone(), false),
    };
    let (forked, agent, session) = forked(ctx, space, launch.agent.take()).await?;
    if !keeps_parent {
        launch.parent = Some(forked);
    }
    (launch.agent, launch.fork) = (Some(agent), Some(session));
    Ok(())
}

/// The session `space` forks and the agent of the fork: the one named,
/// else the one that runs the session. The daemon refuses an agent that
/// cannot start from a fork as it settles the start.
async fn forked(
    ctx: &Context,
    space: Option<SpaceSelector>,
    agent: Option<Agent>,
) -> Result<(SpaceSelector, Agent, AgentSessionId)> {
    let reading = Acting::request(crate::client::agents::session);
    let space = ui::select_space(ctx, space, Fallback::CurrentDirectory(&reading)).await?;
    let AgentSession {
        agent: running,
        session,
        ..
    } = crate::client::agents::session(space.clone())
        .send(&ctx.paths)
        .await?;
    let agent = match agent {
        Some(agent) => agent,
        None => running.name().parse()?,
    };
    Ok((space, agent, session))
}

/// What the agent starts with decides nothing of which workspaces it reaches.
pub(in crate::cli::commands) fn starting() -> Acting {
    Acting::request(|space| {
        crate::client::launches::launch_request(shoal_protocol::launches::Launch {
            in_workspace: Some(Some(space).into()),
            ..Default::default()
        })
    })
}
