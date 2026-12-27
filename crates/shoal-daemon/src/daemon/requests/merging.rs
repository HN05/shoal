//! The daemon's answers to [`MergingMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use shoal_daemon_base::callers::reach::{Need, Question, Reading};
use std::sync::Arc;

use anyhow::Result;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{Body, MergingMethod};
use shoal_protocol::{
    approvals::OutsideReach,
    model::{WorktreeMerge, WorktreeSelector},
    space_names::SpaceSelector,
};

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: MergingMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        MergingMethod::MergePath { space } => {
            Body::MergePath(manager.links.merge_path(&**manager, &space).await?)
        }
        MergingMethod::PreviewMerge {
            workspace,
            push,
            method,
            message,
        } => {
            let options = crate::model::MergeOptions {
                push,
                method,
                message,
                ..Default::default()
            };
            Body::MergePreview(
                manager
                    .spaces
                    .preview_merge(&**manager, &workspace, &options, caller)
                    .await?,
            )
        }
        MergingMethod::MergeWorktrees(merge) => {
            manager.gates.admit()?;
            let merged = manager.spaces.merge_worktrees(&**manager, &merge, caller);
            Body::MergedWorktree(Box::new(merged.await?))
        }
    }))
}

impl Checked for MergingMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::MergePath { .. } => Some(TargetCheck::Space),
            Self::PreviewMerge { .. } => Some(TargetCheck::Workspace),
            // It acts on worktrees, whose state the merge checks itself.
            Self::MergeWorktrees(_) => None,
        }
    }
}

impl Scoped for MergingMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            MergingMethod::MergePath { space } => Some(space),
            MergingMethod::PreviewMerge { workspace, .. } => Some(workspace),
            MergingMethod::MergeWorktrees(merge) => {
                confine_merge(manager, caller, merge).await?;
                None
            }
        })
    }

    fn need(&self) -> Need {
        match self {
            MergingMethod::MergePath { .. } => Need::ReadControlled(Reading::Only),
            MergingMethod::PreviewMerge { .. } | MergingMethod::MergeWorktrees(_) => Need::Control,
        }
    }
}

/// The caller reads the worktree whose work merges and writes the one that
/// takes it. Both are refused together, so that the command asks to reach both
/// at once.
async fn confine_merge(
    manager: &Manager,
    caller: &Caller,
    merge: &mut WorktreeMerge,
) -> Result<()> {
    let source = manager.spaces.selected_worktree(&merge.worktree)?;
    let into = manager.spaces.selected_worktree(&merge.into)?;
    let coordination = &manager.coordination;
    let reads = coordination.ensure_worktree(
        manager,
        caller,
        &source.id,
        Question::Read,
        format!("you cannot read {}", source.label()),
    );
    let writes = coordination.ensure_worktree(
        manager,
        caller,
        &into.id,
        Question::Control,
        format!("you cannot write {}", into.label()),
    );
    OutsideReach::together([reads.await, writes.await])?;
    merge.worktree = WorktreeSelector::Id(source.id);
    merge.into = WorktreeSelector::Id(into.id);
    Ok(())
}
