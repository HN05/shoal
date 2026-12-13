use std::ffi::OsString;

use anyhow::Result;

use crate::cli::{
    context::Context,
    ui::{self, Acting},
};
use shoal_protocol::{runs::CommandKey, space_names::SpaceSelector};
use shoal_workers::execution::CommandRun;

pub(in crate::cli::commands) async fn exec(
    ctx: &Context,
    workspace: Option<SpaceSelector>,
    now: bool,
    command: Vec<OsString>,
) -> Result<i32> {
    let (workspace, directory) = execution_target(ctx, workspace).await?;
    ui::record_workspace(ctx, &workspace).await;
    let argv = command.iter().map(|arg| arg.to_string_lossy().into_owned());
    let run = CommandRun {
        key: CommandKey::Argv(argv.collect()),
        configured: None,
        directory,
        now,
    };
    shoal_workers::execution::run_command(ctx.caller(), workspace, command, Some(run)).await
}

pub(in crate::cli::commands) fn running() -> Acting {
    Acting::here(crate::client::executions::command_run)
}

async fn execution_target(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
) -> Result<(SpaceSelector, Option<std::path::PathBuf>)> {
    let selected = match explicit {
        Some(selector) => Some(ui::named_space(ctx, selector).await?),
        None => None,
    };
    if let Some(found) =
        ui::containing_worktree(ctx, selected.clone(), Some("Run the command")).await?
    {
        return Ok((found.workspace, Some(found.directory)));
    }
    let workspace = match selected {
        Some(selector) => selector,
        None => ui::pick_worktree(ctx, &running()).await?,
    };
    Ok((workspace, None))
}
