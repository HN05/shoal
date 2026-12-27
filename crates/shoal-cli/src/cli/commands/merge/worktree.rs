use anyhow::Result;
use shoal_protocol::model::{MergedWorktree, WorktreeMerge, WorktreeSelector};

use crate::cli::{args::merge::MergeArgs, context::CommandContext, ui};
use crate::forge::items::action::MergeMethod;

pub(super) async fn merge(
    ctx: &CommandContext<MergeArgs>,
    (worktree, into): (Option<WorktreeSelector>, WorktreeSelector),
    args: &MergeArgs,
) -> Result<i32> {
    let source = ui::worktree_here_for(ctx, worktree, "Merge").await?;
    let merge = WorktreeMerge {
        worktree: WorktreeSelector::Id(source.id),
        into,
        method: args.method,
        message: args.message.clone(),
    };
    let merged = crate::client::merging::merge_worktrees(merge)
        .send(&ctx.paths)
        .await?;
    ctx.show(merged, |merged| outln!("{}", report(merged)))?;
    Ok(0)
}

fn report(merged: &MergedWorktree) -> String {
    let (branch, into, commit) = (&merged.branch, &merged.into_branch, &merged.commit);
    let place = merged.into.label();
    let mut report = match merged.method {
        _ if !merged.updated => format!("{into} already contains {branch} ({commit})"),
        MergeMethod::Squash => format!("Squashed {branch} into {into} in {place} ({commit})"),
        MergeMethod::Rebase => format!("Rebased {branch} onto {into} in {place} ({commit})"),
        MergeMethod::Merge if merged.fast_forward => {
            format!("Fast-forwarded {into} to {branch} in {place} ({commit})")
        }
        MergeMethod::Merge => format!("Merged {branch} into {into} in {place} ({commit})"),
    };
    if !merged.carried.is_empty() {
        report.push_str("\nUncommitted files carried over: ");
        report.push_str(&merged.carried.join(", "));
    }
    report
}

#[cfg(test)]
mod tests;
