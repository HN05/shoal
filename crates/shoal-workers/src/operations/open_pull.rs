//! `shoal pr open`'s operation. The daemon records where the PR opening
//! stands before each step, and answers each report with the step to take
//! next, so a worker a restarted daemon starts carries on from there.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::pull_opening::{PullOpeningAction, PullOpeningEvent, PullOpeningStep};

use super::Reporter;
use crate::{
    caller::Caller,
    following::Failed,
    forge::items::create::PullOptions,
    git,
    model::Workspace,
    protocol::operations::{Failure, Step},
};
use shoal_protocol::{links::OpenOutcome, space_names::SpaceSelector};

/// Carry out the PR opening `opening` a step at a time, as the daemon
/// answers.
pub(super) async fn open(caller: Caller<'_>, opening: i64, reporter: &Reporter<'_>) -> Result<()> {
    let mut event = PullOpeningEvent::Begun;
    loop {
        let stepping = (opening, reporter.id.to_owned());
        let action =
            crate::client::operations::step_pull_opening(caller.paths, stepping, event).await?;
        event = match action {
            PullOpeningAction::Push { workspace, labels } => {
                let pushing =
                    push_unless_held(caller, SpaceSelector::Id(workspace), labels, reporter);
                match pushing.await {
                    Ok((_, held)) => PullOpeningEvent::Pushed { held },
                    Err(error) => failed(PullOpeningStep::Push, error),
                }
            }
            PullOpeningAction::Open {
                workspace,
                options,
                held,
            } => match find_or_open(caller, &workspace, options, held, Some(opening)).await {
                Ok(outcome) => PullOpeningEvent::Opened { outcome },
                Err(error) => failed(PullOpeningStep::Open, error),
            },
            PullOpeningAction::End => return Ok(()),
        };
    }
}

fn failed(step: PullOpeningStep, error: anyhow::Error) -> PullOpeningEvent {
    PullOpeningEvent::Failed {
        step,
        failure: crate::following::failure(error),
    }
}

/// Let the daemon find or open the PR of `workspace`'s branch and link it,
/// or record what waits for the user, as `held` says of the branch's push,
/// for the PR opening `opening`.
async fn find_or_open(
    caller: Caller<'_>,
    workspace: &SpaceId,
    options: PullOptions,
    held: bool,
    opening: Option<i64>,
) -> Result<OpenOutcome> {
    crate::client::items::open_pull(SpaceSelector::id(workspace), options, held, opening)
        .send(caller.paths)
        .await
}

/// Push the workspace's branch, then let the daemon find or open the PR and
/// link it, or record what waits for the user, as a step of another
/// operation.
pub(super) async fn push_and_open(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    options: PullOptions,
    reporter: &Reporter<'_>,
) -> Result<OpenOutcome> {
    let (workspace, held) =
        push_unless_held(caller, workspace, options.labels.clone(), reporter).await?;
    find_or_open(caller, &workspace.id, options, held, None).await
}

/// Verify the worktree and ask the daemon whether a PR with `labels` may
/// open before anything leaves the worktree, then push without forcing,
/// unless the `push` permission holds the push for the user; the workspace,
/// and whether the permission holds its push.
async fn push_unless_held(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    labels: Vec<String>,
    reporter: &Reporter<'_>,
) -> Result<(Workspace, bool)> {
    let paths = caller.paths;
    let workspace = crate::client::workspaces::verify(paths, workspace, true).await?;
    workspace.require_branch("shoal pr open")?;
    let checked = SpaceSelector::id(&workspace.id);
    let held = crate::client::items::check_open_pull(paths, checked, labels).await?;
    if !held {
        reporter.step(Step::PushStarted).await?;
        push(caller, &workspace).await?;
        reporter.step(Step::Pushed).await?;
    }
    Ok((workspace, held))
}

/// Push where plain `git push` sends the branch, as a tracked command
/// under the agent account, with the user's Git configuration and hooks.
async fn push(caller: Caller<'_>, workspace: &Workspace) -> Result<()> {
    let branch = workspace.require_branch("shoal pr open")?;
    let target = git::push_target(&workspace.path, branch).await?;
    let code = crate::execution::publish(
        caller,
        SpaceSelector::Id(workspace.id.clone()),
        git::push_command(&target, branch),
    )
    .await?;
    if code != 0 {
        let mut message = format!(
            "git push of {branch} to {} on {} failed (exit {code})",
            target.branch, target.remote
        );
        if let Ok(Some(pull)) = git::fork_head::pull_pushed_to(workspace).await {
            message = format!("{message}; {}", git::fork_head::refused_push_hint(pull));
        }
        return Err(Failed(Failure::PushFailed { message }).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
