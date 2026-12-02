//! `shoal pr open`'s operation.
use anyhow::Result;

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

/// Verify the worktree before anything leaves it, then push without
/// forcing, unless the `push` permission holds the push for the user. Then
/// let the daemon find or open the PR and link it, or record what waits for
/// the user.
pub(super) async fn push_and_open(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    options: PullOptions,
    reporter: &Reporter<'_>,
) -> Result<OpenOutcome> {
    let paths = caller.paths;
    let workspace = crate::client::workspaces::verify(paths, workspace, true).await?;
    workspace.require_branch("shoal pr open")?;
    crate::client::reviews::check_pr_gate(paths, SpaceSelector::id(&workspace.id)).await?;
    let held = crate::client::approvals::push_held(paths, SpaceSelector::id(&workspace.id)).await?;
    if !held {
        reporter.step(Step::PushStarted).await?;
        push(caller, &workspace).await?;
        reporter.step(Step::Pushed).await?;
    }
    crate::client::items::open_pull(SpaceSelector::id(&workspace.id), options, held)
        .send(paths)
        .await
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
