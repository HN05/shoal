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

/// Push the workspace's branch, then let the daemon find or open the PR and
/// link it, or record what waits for the user.
pub(super) async fn push_and_open(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    options: PullOptions,
    reporter: &Reporter<'_>,
) -> Result<OpenOutcome> {
    let (workspace, held) =
        push_unless_held(caller, workspace, options.labels.clone(), reporter).await?;
    crate::client::items::open_pull(SpaceSelector::id(&workspace.id), options, held)
        .send(caller.paths)
        .await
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
