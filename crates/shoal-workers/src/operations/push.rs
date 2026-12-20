//! The push the user approved. The daemon records where the push stands,
//! and answers each report with the step to take next, so a worker that
//! replaces a lost one, or that a restarted daemon starts, carries on.
use std::path::Path;

use anyhow::Result;
use shoal_protocol::{
    approvals::PushSpecification,
    links::approved_push::{ApprovedPushAction, ApprovedPushEvent},
    space_names::SpaceSelector,
};

use super::Reporter;
use crate::{
    caller::Caller,
    following::Failed,
    git,
    model::Workspace,
    protocol::operations::{Failure, Step},
};

/// Carry out the approved push `push` as the daemon answers.
pub(super) async fn push_approved(
    caller: Caller<'_>,
    push: i64,
    reporter: &Reporter<'_>,
) -> Result<()> {
    let mut event = ApprovedPushEvent::Begun;
    loop {
        let stepping = (push, reporter.id.to_owned());
        let action =
            crate::client::operations::step_approved_push(caller.paths, stepping, event).await?;
        event = match action {
            ApprovedPushAction::Push { workspace, push } => {
                let selector = SpaceSelector::Id(workspace);
                let pushing = push_unless_landed(caller, selector, &push, reporter);
                match pushing.await {
                    Ok(()) => ApprovedPushEvent::Pushed,
                    Err(error) => failed(error),
                }
            }
            ApprovedPushAction::Check { workspace, push } => {
                match checked(caller, SpaceSelector::Id(workspace), &push).await {
                    Ok(true) => ApprovedPushEvent::Pushed,
                    Ok(false) => ApprovedPushEvent::Unpushed,
                    Err(error) => failed(error),
                }
            }
            ApprovedPushAction::End => return Ok(()),
        };
    }
}

fn failed(error: anyhow::Error) -> ApprovedPushEvent {
    ApprovedPushEvent::Failed {
        failure: crate::following::failure(error),
    }
}

/// Push exactly `push` unless its remote has it already.
async fn push_unless_landed(
    caller: Caller<'_>,
    selector: SpaceSelector,
    push: &PushSpecification,
    reporter: &Reporter<'_>,
) -> Result<()> {
    let workspace = crate::client::workspaces::verify(caller.paths, selector, false).await?;
    let publish = || async {
        reporter.step(Step::PushStarted).await?;
        let selector = SpaceSelector::Id(workspace.id.clone());
        crate::execution::publish(caller, selector, git::approved_push_command(push)).await
    };
    if let Landing::Failed(code) = land(&workspace.path, push, publish).await? {
        return Err(push_failed(&workspace, push, code).await);
    }
    // Only followers read the step, and the report that follows decides.
    let _ = reporter.reached(Step::Pushed).await;
    Ok(())
}

/// How a push of exactly the approved commit ended at its remote.
#[derive(Debug, PartialEq, Eq)]
enum Landing {
    Found,
    Pushed,
    Failed(i32),
}

/// Publish `push` with `publish` unless its remote has it already, as when
/// a lost worker's push landed. The remote is read again after a failed
/// push, which the remote may have accepted before the failure, or which
/// failed because a lost worker's push landed first and moved the commit
/// a forced push's lease names.
async fn land<P, F>(repo: &Path, push: &PushSpecification, publish: P) -> Result<Landing>
where
    P: FnOnce() -> F,
    F: Future<Output = Result<i32>>,
{
    // The push itself refuses what the approval does not bind, so a check
    // that fails leaves only a repeated forced push or deletion to fail.
    let found = landed(repo, push).await.unwrap_or_else(|error| {
        eprintln!("Could not read the remote before pushing, so pushing: {error:#}");
        false
    });
    if found {
        return Ok(Landing::Found);
    }
    Ok(match publish().await? {
        0 => Landing::Pushed,
        _ if landed(repo, push).await? => Landing::Pushed,
        code => Landing::Failed(code),
    })
}

async fn push_failed(workspace: &Workspace, push: &PushSpecification, code: i32) -> anyhow::Error {
    let mut message = format!(
        "git push of {} to {} failed (exit {code})",
        push.short_destination(),
        push.remote
    );
    if let Ok(Some(pull)) = git::fork_head::pull_pushed_to(workspace).await {
        message = format!("{message}; {}", git::fork_head::refused_push_hint(pull));
    }
    Failed(Failure::PushFailed { message }).into()
}

async fn checked(
    caller: Caller<'_>,
    selector: SpaceSelector,
    push: &PushSpecification,
) -> Result<bool> {
    let workspace = crate::client::workspaces::verify(caller.paths, selector, false).await?;
    landed(&workspace.path, push).await
}

/// Whether the destination has the approved commit where the push goes, or
/// for a deletion, is gone there.
async fn landed(repo: &Path, push: &PushSpecification) -> Result<bool> {
    let destination = &push.destination;
    let remote = git::pushed_commit(repo, &push.remote, push.url.as_deref(), destination);
    Ok(remote.await? == push.commit)
}

#[cfg(test)]
mod tests;
