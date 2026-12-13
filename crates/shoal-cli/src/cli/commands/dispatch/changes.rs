use anyhow::Result;

use crate::cli::{
    args::{
        changes::{BranchCommand, ChangesCommand},
        diff_target::DiffTarget,
        space_arg::ItemSpace,
    },
    commands::{
        base, branch_create, branch_rename, ci, conflicts, diff, edits, forge_branches, items,
        merge, review, unmerge,
    },
    context::Context,
    ui,
};

pub(in crate::cli::commands) async fn run(ctx: Context, command: ChangesCommand) -> Result<i32> {
    match command {
        ChangesCommand::Pr { command } => items::pr(ctx, command).await,
        ChangesCommand::Issue { command } => items::issue(ctx, command).await,
        ChangesCommand::Ci { command } => ci::run(ctx, command).await,
        ChangesCommand::Branch { command } => branch(ctx, command).await,
        ChangesCommand::Diff(args) => {
            let ctx = ctx.typed(&args);
            match (args.thread, args.target) {
                (Some(thread), _) => edits::thread_diff(&ctx, thread, args.since).await,
                (None, Some(DiffTarget::Pr(item))) => diff::pull_diff(&ctx, item).await,
                (None, Some(DiffTarget::CurrentPr)) => diff::current_pull_diff(&ctx).await,
                (None, Some(DiffTarget::Space(space))) => {
                    let workspace = ui::given_space(&ctx, Some(space), ItemSpace::default());
                    diff::diff(&ctx, workspace.await?).await
                }
                (None, None) => {
                    let by_issue = ItemSpace {
                        pr: None,
                        issue: args.issue,
                    };
                    let workspace = ui::given_space(&ctx, None, by_issue).await?;
                    diff::diff(&ctx, workspace).await
                }
            }
        }
        ChangesCommand::Conflicts(args) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            conflicts::conflicts(&ctx, workspace, args.target).await
        }
        ChangesCommand::Review { command } => review::run(ctx, command).await,
        ChangesCommand::Merge(args) => merge::run(&ctx.typed(&args), args).await,
        ChangesCommand::Unmerge(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            unmerge::unmerge(&ctx, space).await
        }
    }
}

async fn branch(ctx: Context, command: BranchCommand) -> Result<i32> {
    match command {
        BranchCommand::Rename(args) => {
            shoal_core::worktree_names::branch_name(&args.branch)?;
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            branch_rename::rename_branch(&ctx, workspace, args.branch).await
        }
        BranchCommand::Create(args) => {
            let ctx = ctx.typed(&args);
            let (workspace, branch) = args.new_branch()?;
            let workspace = ui::given_space(&ctx, workspace, args.by_item).await?;
            branch_create::create_branch(&ctx, workspace, branch).await
        }
        BranchCommand::Base(args) => base::run(ctx, args).await,
        BranchCommand::Ls(args) => {
            let ctx = ctx.typed(&args);
            let filter = forge_branches::MergedFilter {
                merged: args.merged,
                unmerged: args.unmerged,
            };
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            forge_branches::list(&ctx, space, args.repo, filter).await
        }
        BranchCommand::Delete(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            forge_branches::delete(&ctx, space, args.repo, args.branches, args.force).await
        }
    }
}
