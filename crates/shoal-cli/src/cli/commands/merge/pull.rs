use crate::cli::context::CommandContext;
use anyhow::Result;

use crate::{
    cli::{args::merge::MergeArgs, commands::merge_warning},
    forge::items::{action::Action, item::ItemState, reference::ItemInput},
    protocol::RepoTarget,
};
use shoal_protocol::links::pull_merge::{PullMerge, QueueChange};

pub(super) async fn merge(
    ctx: &CommandContext<MergeArgs>,
    target: RepoTarget,
    item: Option<ItemInput>,
    args: &MergeArgs,
) -> Result<i32> {
    let action = action(args);
    let confirmed = match args.confirmation.yes || matches!(action, Action::CancelAutoMerge) {
        true => None,
        false => Some(merge_warning::confirm_pull(ctx, &target, item.clone()).await?),
    };
    let merged = crate::client::items::merge(&ctx.paths, target, item, action.clone(), confirmed);
    let merged = merged.await?;
    let text = format!("{}: {}", outcome(&action, &merged), merged.item.url);
    ctx.emit(&text, merged)?;
    Ok(0)
}

pub(super) fn action(args: &MergeArgs) -> Action {
    let (method, message, delete_branch) = (args.method, args.message.clone(), args.delete_branch);
    if args.cancel_auto {
        return Action::CancelAutoMerge;
    }
    match args.auto {
        true => Action::AutoMerge {
            method,
            message,
            delete_branch,
            head: None,
        },
        false => Action::Merge {
            method,
            message,
            delete_branch,
            head: None,
        },
    }
}

fn outcome(action: &Action, merged: &PullMerge) -> &'static str {
    match (merged.queue, action) {
        (Some(QueueChange::Queued), _) => "PR queued",
        (Some(QueueChange::Unqueued), _) => "PR left the queue",
        (None, Action::CancelAutoMerge) => "Auto-merge canceled",
        // The forge merges now a PR whose checks already pass.
        (None, Action::AutoMerge { .. }) if merged.item.state != ItemState::Merged => {
            "Auto-merge enabled"
        }
        (None, _) => "PR merged",
    }
}

#[cfg(test)]
mod tests;
