use std::ffi::OsString;

use anyhow::{Context as _, Result};

use crate::{
    cli::{
        args::workspace::EditArgs,
        commands::configured,
        context::Context,
        leaf::{Effect, LeafCommand},
        ui::{self, Acting},
    },
    client::output::Text,
    protocol::ConfigTarget,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    config::answers::NamedCommand,
    model::{EnteredWorktree, Space, WorktreeSelector},
    reach::Question,
    space_names::SpaceSelector,
};

const EDIT: &str = "edit";

/// An editor works in the caller's terminal or window, so its run is
/// attached and waits its turn.
const IN_THE_CALLERS_TERMINAL: (bool, bool) = (false, true);

/// The editor's own output is what it prints.
impl LeafCommand for EditArgs {
    const PATH: &'static [&'static str] = &["edit"];
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

pub(in crate::cli::commands) async fn edit(
    ctx: &Context,
    workspace: Option<SpaceSelector>,
    args: Vec<OsString>,
) -> Result<i32> {
    let Some(target) = ui::worktree_target(ctx, workspace).await? else {
        let action = "Open the editor in";
        if let Some(found) = ui::confirmed_containing_worktree(ctx, action).await? {
            return edit_entered(ctx, WorktreeSelector::Id(found.id), args).await;
        }
        let refusal = "name a workspace, or run shoal edit inside a worktree";
        let picked = ui::pick_enterable_worktree(ctx, refusal).await?;
        return edit_worktree(ctx, picked, args).await;
    };
    target.confirm(ctx, "Open the editor")?;
    ui::record_workspace(ctx, &target.workspace).await;
    let workspace = target.workspace;
    if configures_edit(ctx, &workspace).await? {
        return configured::run(ctx, EDIT, Some(workspace), IN_THE_CALLERS_TERMINAL, args).await;
    }
    let path = crate::client::workspaces::inspect(workspace.clone())
        .send(&ctx.paths)
        .await?
        .workspace
        .repository
        .worktree
        .path;
    let command = editor_command(ctx, path.into(), args)?;
    shoal_workers::execution::run_command(ctx.caller(), workspace, command, None).await
}

/// Open the worktree `worktree` names, whose replica here is made first when
/// its home is another machine.
pub(in crate::cli::commands) async fn edit_entered(
    ctx: &Context,
    worktree: WorktreeSelector,
    args: Vec<OsString>,
) -> Result<i32> {
    let entered = crate::client::spaces::enter_worktree(worktree)
        .send(&ctx.paths)
        .await?;
    edit_worktree(ctx, *entered, args).await
}

/// Open a worktree as the space with access to it.
async fn edit_worktree(ctx: &Context, picked: EnteredWorktree, args: Vec<OsString>) -> Result<i32> {
    if !runs_commands(ctx, &picked.space).await? {
        return edit_untracked(ctx, picked, args).await;
    }
    let space = SpaceSelector::Id(picked.space);
    if configures_edit(ctx, &space).await? {
        let opened = (space, &picked.worktree);
        return configured::run_in_worktree(ctx, EDIT, opened, IN_THE_CALLERS_TERMINAL, args).await;
    }
    let command = editor_command(ctx, picked.worktree.path.into(), args)?;
    shoal_workers::execution::run_command(ctx.caller(), space, command, None).await
}

/// Whether Shoal runs commands as `space`: the user has no record, and a
/// chat runs only its agent.
async fn runs_commands(ctx: &Context, space: &SpaceId) -> Result<bool> {
    if space.is_root() {
        return Ok(false);
    }
    let selector = SpaceSelector::id(space);
    let space = crate::client::spaces::present_space(&ctx.paths, &selector, Question::Read)
        .await?
        .with_context(|| format!("no space {selector}"))?;
    Ok(space.worktree().is_some())
}

async fn edit_untracked(
    ctx: &Context,
    picked: EnteredWorktree,
    args: Vec<OsString>,
) -> Result<i32> {
    let worktree = &picked.worktree;
    let space = SpaceSelector::Id(picked.space);
    let inspection = crate::client::workspaces::inspect_in(space, Some(worktree.id.clone()))
        .send(&ctx.paths)
        .await?;
    let space = Space::from(inspection.workspace);
    let configured = configured::command_of(ctx, ConfigTarget::repository_of(&space), EDIT).await?;
    let command = match configured {
        Some(argv) => crate::named_commands::expand_in_worktree(EDIT, &argv, worktree, args)?,
        None => editor_command(ctx, worktree.path.clone().into(), args)?,
    };
    shoal_workers::user_commands::run(ctx.caller(), space, command).await
}

async fn configures_edit(ctx: &Context, space: &SpaceSelector) -> Result<bool> {
    let target = ConfigTarget::Space(space.clone());
    let named = crate::client::config::named_command(&ctx.paths, target, EDIT.to_owned());
    Ok(matches!(named.await?, NamedCommand::Command { .. }))
}

fn editor_command(ctx: &Context, path: OsString, args: Vec<OsString>) -> Result<Vec<OsString>> {
    let mut command =
        editor(["VISUAL", "EDITOR"].map(|name| ctx.env.var_os(name).map(ToOwned::to_owned)))?;
    command.push(path);
    command.extend(args);
    Ok(command)
}

/// Split on whitespace, as in `code --wait`, unless it is not UTF-8.
fn editor(values: [Option<OsString>; 2]) -> Result<Vec<OsString>> {
    let value = values
        .into_iter()
        .flatten()
        .find(|value| !value.to_string_lossy().trim().is_empty())
        .context("set $VISUAL, $EDITOR or [commands] edit to open a workspace")?;
    Ok(match value.to_str() {
        Some(value) => value.split_whitespace().map(OsString::from).collect(),
        None => vec![value],
    })
}

pub(super) fn editing() -> Acting {
    Acting::here(crate::client::executions::command_run)
}

#[cfg(test)]
mod tests;
