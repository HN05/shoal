use crate::cli::ui::Acting;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::items::Merged as MergeOutcome;
use anyhow::Result;

use crate::{
    cli::{
        args::merge::{MergeArgs, Merged},
        commands::items::select_item_target,
        ui::{self, Fallback},
    },
    forge::items::{link::ItemKind, reference::ItemInput},
    model::MergePath,
    protocol::{ItemContext, RepoTarget, operations::OperationSpec},
};

mod local;
mod pull;
mod worktree;

impl LeafCommand for MergeArgs {
    const PATH: &'static [&'static str] = &["merge"];
    const EFFECT: Effect = Effect::Action;
    type Output = MergeOutcome;
}

pub(super) async fn run(ctx: &CommandContext<MergeArgs>, args: MergeArgs) -> Result<i32> {
    match args.merged()? {
        Merged::Pr(item) => merge_named(ctx, &args, item).await,
        Merged::CurrentPr => {
            let url = ui::current_item(ctx, shoal_selectors::Current::Pr).await?;
            merge_named(ctx, &args, Some(ItemInput::Url(url))).await
        }
        Merged::Work => merge_work(ctx, &args).await,
        Merged::Worktree { worktree, into } => worktree::merge(ctx, (worktree, into), &args).await,
    }
}

/// `None` where the arguments conflict, which the merge refuses before any
/// picker, or name worktrees, which no space picker offers.
pub(super) fn acting(args: &MergeArgs) -> Option<Acting> {
    Some(match args.merged().ok()? {
        Merged::Pr(item) => merging_pr(item, args),
        Merged::CurrentPr => merging_pr(None, args),
        Merged::Work => merging_work(),
        Merged::Worktree { .. } => return None,
    })
}

fn merging_pr(item: Option<ItemInput>, args: &MergeArgs) -> Acting {
    let action = pull::action(args);
    crate::cli::commands::items::in_context(move |target| {
        crate::client::items::act(target, ItemKind::Pr, item.clone(), action.clone())
    })
}

/// A space without a PR merges in an operation on the machine that runs it,
/// into the default branch of that machine's checkout.
fn merging_work() -> Acting {
    Acting::request(|workspace| {
        let spec = OperationSpec::Merge {
            workspace,
            options: Default::default(),
        };
        crate::client::operations::start_request(spec, None)
    })
}

async fn merge_named(
    ctx: &CommandContext<MergeArgs>,
    args: &MergeArgs,
    item: Option<ItemInput>,
) -> Result<i32> {
    let named = match &item {
        Some(item) => format!("PR {item}"),
        None => "the space's linked PR".to_owned(),
    };
    args.ensure_pull_flags(&named)?;
    let space = ui::maybe_space_of(ctx, args.space.clone()).await?;
    let repo = args.repo.name.clone();
    let merging = merging_pr(item.clone(), args);
    let target = select_item_target(ctx, space, repo, item.as_ref(), &merging).await?;
    pull::merge(ctx, target, item, args).await
}

async fn merge_target(
    ctx: &CommandContext<MergeArgs>,
    args: &MergeArgs,
) -> Result<ui::WorktreeTarget> {
    let merging = merging_work();
    if let Some(space) = ui::maybe_space_of(ctx, args.space.clone()).await? {
        let selected = ui::select_space(ctx, Some(space), Fallback::Picker(&merging)).await?;
        return Ok(ui::WorktreeTarget::named(selected));
    }
    let target = match ui::worktree_target(ctx, None).await? {
        Some(target) => target,
        None => ui::WorktreeTarget::named(ui::pick_worktree(ctx, &merging).await?),
    };
    ui::record_workspace(ctx, &target.workspace).await;
    Ok(target)
}

async fn merge_work(ctx: &CommandContext<MergeArgs>, args: &MergeArgs) -> Result<i32> {
    let selected = merge_target(ctx, args).await?;
    match crate::client::merging::merge_path(selected.workspace.clone())
        .send(&ctx.paths)
        .await?
    {
        MergePath::Pr { pr } => {
            args.ensure_pull_flags(&pr.selector().to_string())?;
            if !args.confirmation.yes {
                selected.confirm(ctx, "Merge the PR")?;
            }
            let target = RepoTarget {
                context: Some(ItemContext::space(selected.workspace)),
                repository: None,
            };
            pull::merge(ctx, target, Some(pr.into()), args).await
        }
        MergePath::Local => {
            args.ensure_local_flags(&named_space(args))?;
            if !args.confirmation.yes {
                selected.confirm(ctx, "Merge the branch")?;
            }
            local::merge(ctx, selected.workspace, args).await
        }
    }
}

fn named_space(args: &MergeArgs) -> String {
    match &args.space {
        Some(space) => format!("space {space}"),
        None => "this space".to_owned(),
    }
}
