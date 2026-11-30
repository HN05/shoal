//! Giving a workspace at a commit a branch of its own, or one that pushes
//! to the head of the fork PR it is at.
use crate::cli::args::changes::BranchCreateArgs;
use crate::cli::{context::CommandContext, leaf::LeafCommand};
use anyhow::Result;

use crate::cli::ui::{self, Acting, Fallback};
use shoal_protocol::{protocol::NewBranch, space_names::SpaceSelector};

impl LeafCommand for BranchCreateArgs {
    const PATH: &'static [&'static str] = &["branch", "create"];
    type Output = shoal_protocol::model::Workspace;
}

pub(in crate::cli::commands) async fn create_branch(
    ctx: &CommandContext<BranchCreateArgs>,
    workspace: Option<SpaceSelector>,
    branch: NewBranch,
) -> Result<i32> {
    let creating = creating();
    let workspace = ui::select_workspace(ctx, workspace, Fallback::CurrentDirectory(&creating));
    let workspace = workspace.await?;
    let created = (crate::client::workspaces::create_branch(workspace, branch))
        .send(&ctx.paths)
        .await?;
    ctx.show(created, |workspace| {
        outln!(
            "{} is on the new branch {}",
            workspace.label(),
            workspace.branch_or_name()
        )
    })?;
    Ok(0)
}

/// The new name decides nothing of which workspaces a creation reaches.
pub(super) fn creating() -> Acting {
    Acting::request(|space| {
        crate::client::workspaces::create_branch(space, NewBranch::Named(String::new()))
    })
}
