//! `label delete`: deleting one of a repository's own labels once the
//! caller confirms what it removes, or proposing the deletion.
use anyhow::{Result, ensure};

use crate::cli::{
    args::repository::LabelDeleteArgs,
    commands::items::select_repo_context,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
    ui,
};
use shoal_protocol::links::label::{DeletionStep, LabelDeletion, PlannedDeletion};

impl LeafCommand for LabelDeleteArgs {
    const PATH: &'static [&'static str] = &["label", "delete"];
    const EFFECT: Effect = Effect::Action;
    type Output = LabelDeletion;

    fn answer(&self) -> Option<bool> {
        Some(self.confirmation.yes)
    }
}

pub(in crate::cli::commands) async fn delete(
    ctx: &CommandContext<LabelDeleteArgs>,
    args: LabelDeleteArgs,
) -> Result<i32> {
    let replan = replan_command(&args.name, args.repo.name.as_deref());
    let target = select_repo_context(ctx, args.repo.name).await?;
    let step = DeletionStep::Plan { name: args.name };
    let planning = crate::client::items::delete_label(target.clone(), step).send(&ctx.paths);
    let outcome = match ctx.progress("Counting the label's uses", planning).await? {
        LabelDeletion::Planned(planned) => {
            let yes = args.confirmation.yes;
            settle(
                yes || ui::confirm(ctx, &preview(&planned), "--yes")?,
                &planned,
            )?;
            let step = DeletionStep::Confirm { plan: planned.plan };
            let deleting = crate::client::items::delete_label(target, step).send(&ctx.paths);
            let deleted = ctx.progress("Deleting the label", deleting).await;
            deleted.map_err(|error| plan_again(error, &replan))?
        }
        outcome => outcome,
    };
    ctx.emit(&outcome_text(&outcome), outcome)?;
    Ok(0)
}

/// Refuse the deletion of `planned` unless the caller confirmed it.
fn settle(confirmed: bool, planned: &PlannedDeletion) -> Result<()> {
    let name = &planned.plan.label.label.name;
    ensure!(confirmed, "deletion canceled; label {name} is unchanged");
    Ok(())
}

/// `error` of a confirmed deletion, which keeps the daemon's code, with the
/// command `replan` that plans the deletion again.
fn plan_again(error: anyhow::Error, replan: &str) -> anyhow::Error {
    error.context(format!(
        "could not delete the label; run {replan} again to review a fresh plan"
    ))
}

/// The command that plans the deletion of `name` in `repo` again.
fn replan_command(name: &str, repo: Option<&str>) -> String {
    let mut words = vec!["shoal", "label", "delete", name];
    if let Some(repo) = repo {
        words.extend(["--repo", repo]);
    }
    shlex::try_join(words.iter().copied()).unwrap_or_else(|_| words.join(" "))
}

/// What the deletion removes: the label, where, and the open issues and
/// PRs that carry it, counted apart.
fn preview(planned: &PlannedDeletion) -> String {
    let plan = &planned.plan;
    [
        format!(
            "Delete label {} from {}",
            plan.label.label.name, planned.repository
        ),
        format!("  Label        {}", plan.label.label.described()),
        format!("  Open issues  {}", plan.uses.open_issues),
        format!("  Open PRs     {}, drafts included", plan.uses.open_prs),
        CLOSED.to_owned(),
    ]
    .join("\n")
}

const CLOSED: &str = "Closed issues and PRs lose the label too.";

fn outcome_text(outcome: &LabelDeletion) -> String {
    match outcome {
        LabelDeletion::Planned(planned) => preview(planned),
        LabelDeletion::Deleted(deleted) => format!(
            "Deleted label {} from {}, which was on {}.\nClosed issues and PRs lost it too.",
            deleted.plan.label.label.name, deleted.repository, deleted.plan.uses
        ),
        LabelDeletion::Proposed(proposed) => format!(
            "Label deletion proposed for approval {}: the approver sees the label's open issues and PRs and decides whether Shoal deletes it, and the decision arrives as a message.",
            proposed.proposed.number.approval()
        ),
    }
}

#[cfg(test)]
mod tests;
