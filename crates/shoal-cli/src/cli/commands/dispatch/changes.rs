use anyhow::Result;

use crate::cli::{
    args::changes::{BranchCommand, ChangesCommand},
    commands::{
        base, branch_create, branch_rename, changes, ci, conflicts, diff, forge_branches, items,
        merge, review, unmerge,
    },
    context::Context,
};

pub(in crate::cli::commands) async fn run(ctx: Context, command: ChangesCommand) -> Result<i32> {
    match command {
        ChangesCommand::Pr { command } => items::pr(ctx, command).await,
        ChangesCommand::Issue { command } => items::issue(ctx, command).await,
        ChangesCommand::Ci { command } => ci::run(ctx, command).await,
        ChangesCommand::Branch { command } => branch(ctx, command).await,
        ChangesCommand::Diff(args) => {
            let ctx = ctx.typed(&args);
            match args.thread {
                Some(thread) => changes::thread_diff(&ctx, thread, args.since).await,
                None => diff::diff(&ctx, args.workspace).await,
            }
        }
        ChangesCommand::Conflicts(args) => {
            conflicts::conflicts(&ctx.typed(&args), args.workspace, args.target).await
        }
        ChangesCommand::Review { command } => review::run(ctx, command).await,
        ChangesCommand::Merge(args) => merge::run(&ctx.typed(&args), args).await,
        ChangesCommand::Unmerge(args) => unmerge::unmerge(&ctx.typed(&args), args.space).await,
    }
}

async fn branch(ctx: Context, command: BranchCommand) -> Result<i32> {
    match command {
        BranchCommand::Rename(args) => {
            branch_rename::rename_branch(&ctx.typed(&args), args.workspace, args.branch).await
        }
        BranchCommand::Create(args) => {
            let (workspace, branch) = args.new_branch()?;
            branch_create::create_branch(&ctx.typed(&args), workspace, branch).await
        }
        BranchCommand::Base(args) => base::run(ctx, args).await,
        BranchCommand::Ls(args) => {
            let ctx = ctx.typed(&args);
            let filter = forge_branches::MergedFilter {
                merged: args.merged,
                unmerged: args.unmerged,
            };
            forge_branches::list(&ctx, args.space, args.repo, filter).await
        }
        BranchCommand::Delete(args) => {
            let ctx = ctx.typed(&args);
            forge_branches::delete(&ctx, args.space, args.repo, args.branches, args.force).await
        }
    }
}
