use anyhow::{Result, ensure};
use shoal_protocol::{
    branches::{BranchDeletion, BranchPlanDigest, DeletedBranch},
    model::BranchTarget,
    protocol::RepoTarget,
};

use crate::{
    cli::{
        args::changes::BranchDeleteArgs,
        context::{CommandContext, Context},
        leaf::{Effect, LeafCommand},
        ui,
    },
    client::branches,
};

impl LeafCommand for BranchDeleteArgs {
    const PATH: &'static [&'static str] = &["branch", "delete"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<DeletedBranch>;

    fn answer(&self) -> Option<bool> {
        Some(self.confirmation.yes)
    }
}

pub(in crate::cli::commands) async fn run(
    ctx: &CommandContext<BranchDeleteArgs>,
    args: BranchDeleteArgs,
) -> Result<i32> {
    let space = ui::given_space(ctx, args.space, args.by_item).await?;
    let target = super::target(ctx, space, args.repo).await?;
    let deletion = if args.merged {
        let plan = confirm_merged(ctx, &target, args.confirmation.yes).await?;
        if plan.is_empty() {
            ctx.emit("No merged branches to delete", Vec::<DeletedBranch>::new())?;
            return Ok(0);
        }
        BranchDeletion::Merged(BranchPlanDigest::of(&plan)?)
    } else {
        BranchDeletion::Named {
            branches: args.branches,
            force: args.force,
        }
    };
    let deletion = branches::delete(&ctx.paths, target, deletion);
    let deleted = ctx.progress("Deleting branches", deletion).await?;
    ctx.show(deleted, |deleted| render(deleted))?;
    Ok(0)
}

fn render(deleted: &[DeletedBranch]) {
    for branch in deleted {
        outln!("Deleted branch {} at {}", branch.name, branch.head.short());
    }
}

async fn confirm_merged(
    ctx: &Context,
    target: &RepoTarget,
    yes: bool,
) -> Result<Vec<BranchTarget>> {
    let planning = branches::plan_merged_deletion(&ctx.paths, target.clone());
    let plan = ctx.progress("Checking merged branches", planning).await?;
    if !plan.is_empty() {
        confirm(ctx, &plan, yes)?;
    }
    Ok(plan)
}

fn confirm(ctx: &Context, plan: &[BranchTarget], yes: bool) -> Result<()> {
    if !yes {
        ensure!(
            ui::confirm(ctx, &preview(plan), "--yes")?,
            "deletion canceled"
        );
    } else if !ctx.json {
        eprintln!("{}", preview(plan));
    }
    Ok(())
}

fn preview(plan: &[BranchTarget]) -> String {
    let mut action = String::from("Delete these merged branches from the forge");
    for target in plan {
        action.push_str(&format!("\n  {}  {}", target.branch, target.head.short()));
    }
    action
}

#[cfg(test)]
mod tests;
