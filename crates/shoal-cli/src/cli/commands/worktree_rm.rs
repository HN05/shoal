use anyhow::Result;
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::removal::WorktreeGoes;

use crate::cli::{
    args::workspace::WorktreeRmArgs,
    context::CommandContext,
    ui::{self, Acting},
};

impl crate::cli::leaf::LeafCommand for WorktreeRmArgs {
    const PATH: &'static [&'static str] = &["worktree", "rm"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = WorktreeGoes;
}

pub(super) async fn rm(
    ctx: &CommandContext<WorktreeRmArgs>,
    worktree: Option<WorktreeSelector>,
) -> Result<i32> {
    let found = ui::worktree_for(ctx, worktree, &removing(), "Remove").await?;
    let goes = (crate::client::removal::remove_worktree(WorktreeSelector::Id(found.id.clone())))
        .send(&ctx.paths)
        .await?;
    let label = found.label();
    let text = match goes {
        WorktreeGoes::Now => format!("Shoal removed {label} for every space"),
        WorktreeGoes::AfterTurn => format!(
            "Shoal removes {label} for every space after this turn of the agent working there, which then carries on in the repository checkout"
        ),
        WorktreeGoes::Shortly => format!(
            "Shoal removes {label} for every space; the stopped agent that worked there moves to the repository checkout and stays stopped until shoal resume"
        ),
    };
    ctx.emit(&text, goes)?;
    Ok(0)
}

/// The picker offers the workspaces whose removal checks the caller may
/// make, whose worktrees it may then remove.
pub(super) fn removing() -> Acting {
    Acting::request(|space| crate::client::removal::check(space, false))
}
