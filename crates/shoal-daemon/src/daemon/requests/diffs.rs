//! The daemon's answers to [`DiffMethod`] requests, who may send them, and what
//! each requires of the space it acts on.
use std::sync::Arc;

use anyhow::Result;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use super::items::{own_context, read_context_space};
use crate::protocol::{Body, DiffMethod};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{diffs::DiffOutput, model::DiffRun};
use shoal_protocol::{scope_tokens::ScopeToken, space_names::SpaceSelector};

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: DiffMethod,
    caller: &Caller,
    scope: Option<&ScopeToken>,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        DiffMethod::DiffBase { workspace } => {
            let mut base = manager.spaces.diff_base(&**manager, &workspace).await?;
            base.machine = super::forwarded::answering_machine(manager, scope).await?;
            base.run = diff_run(manager, caller, &base.workspace_id).await?;
            Body::DiffBase(base)
        }
        DiffMethod::Conflicts { workspace, target } => Body::Conflicts(
            manager
                .spaces
                .check_conflicts(&**manager, &workspace, target)
                .await?,
        ),
        DiffMethod::Diff { workspace, display } => {
            let diff = manager
                .spaces
                .start_diff(&**manager, &workspace, display)
                .await?;
            let manager = manager.clone();
            return Ok(Answer::connection(
                move |stream, request_id, guard| async move {
                    manager
                        .spaces
                        .stream_diff(stream, request_id, diff, guard)
                        .await
                },
            ));
        }
        DiffMethod::PullDiff { target, item } => {
            let diff = manager.links.pull_diff(&**manager, &target, item, caller);
            let frames = diff.await.map(|diff| DiffOutput::finished(diff.as_bytes()));
            return Ok(Answer::frames(frames, Body::Diff));
        }
    }))
}

/// How `caller` runs its diff of the workspace `id`, as [`DiffRun::of`]
/// decides from whether its own space is a chat and whether it controls
/// the workspace.
async fn diff_run(manager: &Manager, caller: &Caller, id: &SpaceId) -> Result<DiffRun> {
    let own = manager.spaces.find_space(&caller.space_id).await?;
    let chat = own.is_some_and(|own| own.is_chat());
    let controls = (manager.coordination)
        .reaches(manager, caller, id, Question::Control)
        .await?;
    Ok(DiffRun::of(chat, controls))
}

impl Checked for DiffMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::DiffBase { .. } | Self::Conflicts { .. } | Self::Diff { .. } => {
                Some(TargetCheck::Workspace)
            }
            Self::PullDiff { .. } => Some(TargetCheck::Space),
        }
    }
}

impl Scoped for DiffMethod {
    /// A PR's diff is read as the forge's reads from the space's
    /// repository are.
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            DiffMethod::DiffBase { workspace }
            | DiffMethod::Conflicts { workspace, .. }
            | DiffMethod::Diff { workspace, .. } => Some(workspace),
            DiffMethod::PullDiff { target, .. } => {
                let context = own_context(caller, target);
                read_context_space(manager, caller, context).await?
            }
        })
    }

    fn question(&self) -> Question {
        match self {
            DiffMethod::DiffBase { .. }
            | DiffMethod::Conflicts { .. }
            | DiffMethod::Diff { .. }
            | DiffMethod::PullDiff { .. } => Question::Read,
        }
    }
}

#[cfg(test)]
mod tests;
