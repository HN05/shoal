//! `shoal diff`.
mod elsewhere;

use crate::cli::{args::changes::DiffArgs, leaf::LeafCommand};
use std::{ffi::OsString, path::Path};

use anyhow::{Context as _, Result};

use crate::{
    cli::{
        context::Context,
        ui::{self, Acting, Fallback},
    },
    execution,
};
use shoal_git as git;
use shoal_protocol::model::DiffRun;
use shoal_protocol::space_names::SpaceSelector;

/// A thread's edits print as JSON; a workspace's diff passes Git's through.
impl LeafCommand for DiffArgs {
    const PATH: &'static [&'static str] = &["diff"];
    type Output = Vec<shoal_protocol::edits::EditDiff>;
}

pub(in crate::cli::commands) async fn diff(
    ctx: &Context,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let reading = reading();
    let workspace = ui::select_workspace(ctx, workspace, Fallback::CurrentDirectory(&reading));
    let base = (crate::client::diffs::diff_base(workspace.await?))
        .send(&ctx.paths)
        .await?;
    // Another machine has the worktree, so its Git writes the diff.
    if base.machine.is_some() {
        return elsewhere::diff(ctx, SpaceSelector::Id(base.workspace_id)).await;
    }
    let command = git::diff_command(base.commit.as_str());
    match base.run {
        DiffRun::Command => {
            let workspace = SpaceSelector::Id(base.workspace_id);
            shoal_workers::execution::run(ctx.caller(), workspace, command, None).await
        }
        DiffRun::Read => diff_untracked(&base.path, &command),
    }
}

/// Read a workspace's diff without running anything there as the
/// workspace's, so no tracked execution counts it as its use.
fn diff_untracked(path: &Path, command: &[OsString]) -> Result<i32> {
    let mut diff = std::process::Command::new(&command[0]);
    crate::env::hand_down(&mut diff);
    let status = diff
        .args(&command[1..])
        .current_dir(path)
        .status()
        .context("run git diff")?;
    Ok(execution::exit_code(status))
}

/// A read of the base it diffs against, which another machine's workspace's
/// machine answers.
pub(super) fn reading() -> Acting {
    Acting::request(crate::client::diffs::diff_base)
}
