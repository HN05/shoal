use anyhow::{Context as _, Result};
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::space_names::SpaceSelector;

use crate::cli::args::workspace::WorktreeAddArgs;
use crate::cli::context::CommandContext;
use crate::cli::ui::{self, Acting, Fallback};
use crate::model::Workspace;
use crate::protocol::{CreationOptions, ItemContext};

impl crate::cli::leaf::LeafCommand for WorktreeAddArgs {
    const PATH: &'static [&'static str] = &["worktree", "add"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = Workspace;
}

pub(super) async fn add(
    ctx: &CommandContext<WorktreeAddArgs>,
    args: WorktreeAddArgs,
) -> Result<i32> {
    // A supplied branch fails before the space picker opens.
    if let Some(branch) = &args.branch {
        shoal_refs::check_branch_name(branch)?;
    }
    let base = ui::current_space_text(ctx, args.base.clone()).await?;
    let space = ui::maybe_space_of(ctx, args.space).await?;
    let acting = adding();
    let space = ui::select_workspace(ctx, space, Fallback::Picker(&acting)).await?;
    let branch = branch_name(ctx, &space, args.branch, args.issue).await?;
    let options = CreationOptions {
        skip_setup: args.skip_setup,
        ..Default::default()
    };
    let added = crate::client::workspaces::add_worktree(space, branch, base, options);
    let mut workspace = ctx
        .progress("Adding the worktree", added.send(&ctx.paths))
        .await?;
    if !args.skip_setup {
        let worktree = WorktreeSelector::Id(workspace.repository.worktree.id.clone());
        let set_up = shoal_workers::preparation::setup_worktree(&ctx.paths, &**ctx, worktree, true);
        let Some(set_up) = set_up.await? else {
            return Ok(1);
        };
        workspace = set_up.finish(&ctx.paths, &**ctx).await?;
    }
    let number = workspace.repository.worktree.number;
    let branch = workspace.branch().map_or("", |branch| branch.as_str());
    let text = format!(
        "{} added worktree w{number} on {branch} at {}",
        workspace.name,
        workspace.path.display()
    );
    ctx.emit(&text, workspace)?;
    Ok(0)
}

async fn branch_name(
    ctx: &CommandContext<WorktreeAddArgs>,
    space: &SpaceSelector,
    branch: Option<String>,
    issue: Option<crate::forge::items::reference::ItemInput>,
) -> Result<String> {
    if let Some(branch) = branch {
        return Ok(branch);
    }
    let issue = issue.context("name the new worktree's branch, or pass --issue")?;
    let context = ItemContext::space(space.clone());
    Ok(super::issues::load(ctx, context, issue)
        .await?
        .branch_name())
}

fn adding() -> Acting {
    Acting::request(|space| {
        let options = CreationOptions::default();
        crate::client::workspaces::add_worktree(space, "branch".into(), None, options)
    })
}
