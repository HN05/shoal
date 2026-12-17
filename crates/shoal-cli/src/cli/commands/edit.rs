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
use shoal_protocol::{config::answers::NamedCommand, space_names::SpaceSelector};

const EDIT: &str = "edit";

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
    let workspace =
        ui::select_worktree(ctx, workspace, &editing(), Some("Open the editor")).await?;
    let target = ConfigTarget::Space(workspace.clone());
    let named = crate::client::config::named_command(&ctx.paths, target, EDIT.to_owned());
    if let NamedCommand::Command { .. } = named.await? {
        // An editor works in the caller's terminal or window.
        let (now, attached) = (false, true);
        return configured::run(ctx, EDIT, Some(workspace.clone()), (now, attached), args).await;
    }
    let mut command =
        editor(["VISUAL", "EDITOR"].map(|name| ctx.env.var_os(name).map(ToOwned::to_owned)))?;
    command.push(
        crate::client::workspaces::inspect(workspace.clone())
            .send(&ctx.paths)
            .await?
            .workspace
            .repository
            .worktree
            .path
            .into(),
    );
    command.extend(args);
    shoal_workers::execution::run_command(ctx.caller(), workspace, command, None).await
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
