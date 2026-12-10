use crate::cli::args::changes::BranchRenameArgs;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;

use crate::cli::ui::{self, Acting, Fallback};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for BranchRenameArgs {
    const PATH: &'static [&'static str] = &["branch", "rename"];
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::model::Workspace;
}

pub(in crate::cli::commands) async fn rename_branch(
    ctx: &CommandContext<BranchRenameArgs>,
    workspace: Option<SpaceSelector>,
    branch: String,
) -> Result<i32> {
    let renaming = renaming();
    let workspace = ui::select_workspace(ctx, workspace, Fallback::CurrentDirectory(&renaming));
    let workspace = workspace.await?;
    let renamed = (crate::client::workspaces::rename_branch(workspace.clone(), branch))
        .send(&ctx.paths)
        .await?;
    ctx.show(renamed, |workspace| {
        outln!(
            "Renamed the branch of {} to {}",
            workspace.label(),
            workspace.branch_or_name()
        )
    })?;
    Ok(0)
}

/// The new name decides nothing of which workspaces a rename reaches.
pub(super) fn renaming() -> Acting {
    Acting::request(|space| crate::client::workspaces::rename_branch(space, String::new()))
}
