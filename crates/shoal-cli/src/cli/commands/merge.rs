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
    }
}

/// `None` where the arguments conflict, which the merge refuses before any
/// picker.
pub(super) fn acting(args: &MergeArgs) -> Option<Acting> {
    Some(match args.merged().ok()? {
        Merged::Pr(item) => merging_pr(item, args),
        Merged::CurrentPr => merging_pr(None, args),
        Merged::Work => merging_work(),
    })
}

fn merging_pr(item: Option<ItemInput>, args: &MergeArgs) -> Acting {
    let action = pull::action(args).0;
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

async fn merge_work(ctx: &CommandContext<MergeArgs>, args: &MergeArgs) -> Result<i32> {
    let merging = merging_work();
    let space = match ui::maybe_space_of(ctx, args.space.clone()).await? {
        Some(space) => ui::select_space(ctx, Some(space), Fallback::Picker(&merging)).await?,
        None => ui::select_worktree(ctx, None, &merging, Some("Merge work")).await?,
    };
    match crate::client::merging::merge_path(space.clone())
        .send(&ctx.paths)
        .await?
    {
        MergePath::Pr { pr } => {
            args.ensure_pull_flags(&pr.selector().to_string())?;
            let target = RepoTarget {
                context: Some(ItemContext::space(space)),
                repository: None,
            };
            pull::merge(ctx, target, Some(pr.into()), args).await
        }
        MergePath::Local => {
            args.ensure_local_flags(&named_space(args))?;
            local::merge(ctx, space, args).await
        }
    }
}

fn named_space(args: &MergeArgs) -> String {
    match &args.space {
        Some(space) => format!("space {space}"),
        None => "this space".to_owned(),
    }
}
