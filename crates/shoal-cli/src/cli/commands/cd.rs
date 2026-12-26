use anyhow::{Result, ensure};

use crate::cli::{
    args::{space_arg::ItemSpace, workspace::CdArgs},
    context::CommandContext,
    leaf::{Effect, LeafCommand},
    recent, shell,
    ui::{self, Acting},
};
use shoal_protocol::model::{DirectoryChange, DirectoryTarget, WorktreeSelector};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for CdArgs {
    const PATH: &'static [&'static str] = &["cd"];
    const EFFECT: Effect = Effect::Read;
    type Output = DirectoryChange;
}

pub(in crate::cli::commands) async fn cd(
    ctx: &CommandContext<CdArgs>,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let Some(workspace) = workspace else {
        let refusal = "name a worktree, as w12, a checkout, as r, or a space";
        let picked = ui::pick_enterable_worktree(ctx, refusal).await?;
        let to = DirectoryTarget::Worktree(WorktreeSelector::Id(picked.worktree.id));
        return change_directory(ctx, to, &ItemSpace::default()).await;
    };
    let workspace = ui::explicit_workspace(ctx, workspace).await?;
    let workspace = crate::client::spaces::enter(workspace)
        .send(&ctx.paths)
        .await?;
    navigate(ctx, workspace.workdir.path()).await?;
    Ok(0)
}

pub(in crate::cli::commands) async fn change_directory(
    ctx: &CommandContext<CdArgs>,
    to: DirectoryTarget,
    by_item: &ItemSpace,
) -> Result<i32> {
    ensure!(
        by_item.pr.is_none() && by_item.issue.is_none(),
        "--pr and --issue select a space, which a worktree or checkout replaces"
    );
    let change = (crate::client::spaces::change_directory(to))
        .send(&ctx.paths)
        .await?;
    match change {
        DirectoryChange::Enters { path } => navigate(ctx, &path).await?,
        DirectoryChange::Moves {
            number,
            ref name,
            ref worktree,
        } => {
            let space = shoal_protocol::space_names::label(number, name);
            let to = (worktree.as_ref())
                .map_or("its repository's checkout".to_owned(), |worktree| {
                    worktree.label()
                });
            let text =
                format!("{space} moves into {to} once this turn ends, and you continue there");
            ctx.emit(&text, change.clone())?;
        }
    }
    Ok(0)
}

async fn navigate(ctx: &CommandContext<CdArgs>, path: &std::path::Path) -> Result<()> {
    recent::record_worktree_move(ctx, path).await;
    let directory = DirectoryChange::Enters {
        path: path.to_owned(),
    };
    ctx.emit(&path.display().to_string(), directory)?;
    shell::navigate(ctx, path)
}

/// Only this machine has the workspace's directory.
pub(super) fn entering() -> Acting {
    Acting::here(crate::client::spaces::enter)
}
