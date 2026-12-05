//! The push the user approved, in the operation approving it started.
use anyhow::Result;

use super::Reporter;
use crate::{
    caller::Caller,
    following::Failed,
    git,
    protocol::operations::{Failure, Step},
};
use shoal_protocol::{
    approvals::{ApprovalRequest, PushSpecification},
    space_names::SpaceSelector,
};

pub(super) async fn push_approved(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    approval: String,
    push: PushSpecification,
    reporter: &Reporter<'_>,
) -> Result<Box<ApprovalRequest>> {
    let paths = caller.paths;
    reporter.step(Step::PushStarted).await?;
    let command = git::approved_push_command(&push);
    let failure = match crate::execution::publish(caller, workspace, command).await {
        Ok(0) => None,
        Ok(code) => Some(format!(
            "git push of {} to {} failed (exit {code})",
            push.short_destination(),
            push.remote
        )),
        Err(error) => Some(format!("{error:#}")),
    };
    if failure.is_none() {
        reporter.reached(Step::Pushed).await?;
    }
    let operation = reporter.id.to_owned();
    let decided =
        crate::client::approvals::finish_push(paths, approval, operation, failure.clone()).await;
    match failure {
        Some(message) => Err(Failed(Failure::PushFailed { message }).into()),
        None => decided,
    }
}
