use shoal_daemon_base::callers::reach::{Need, Reading};
use std::sync::Arc;

use anyhow::Result;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use super::items::{change_context_space, own_context, read_context_space};
use crate::protocol::{Body, BranchMethod};
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: BranchMethod,
    caller: &Caller,
) -> Result<Answer> {
    match method {
        BranchMethod::ListForgeBranches { target, merged } => {
            let listed = manager
                .links
                .list_branches(&**manager, &target, merged, caller)
                .await;
            Ok(Answer::pages(listed, Body::ForgeBranches))
        }
        BranchMethod::PlanMergedBranchDeletion { target } => {
            let planned = manager
                .links
                .plan_merged_branch_deletion(&**manager, &target, caller);
            Ok(Answer::pages(planned.await, Body::PlannedBranches))
        }
        BranchMethod::DeleteForgeBranches { target, deletion } => {
            let deleted = manager
                .links
                .delete_branches(&**manager, &target, &deletion, caller);
            Ok(Answer::pages(deleted.await, Body::DeletedBranches))
        }
    }
}

impl Checked for BranchMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::ListForgeBranches { .. }
            | Self::PlanMergedBranchDeletion { .. }
            | Self::DeleteForgeBranches { .. } => Some(TargetCheck::Space),
        }
    }
}

impl Scoped for BranchMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        match self {
            BranchMethod::ListForgeBranches { target, .. } => {
                read_context_space(manager, caller, own_context(caller, target)).await
            }
            // The `push` permission decides a deletion once it knows the
            // commits it deletes.
            BranchMethod::PlanMergedBranchDeletion { target }
            | BranchMethod::DeleteForgeBranches { target, .. } => {
                let context = own_context(caller, target);
                Ok(Some(change_context_space(manager, caller, context).await?))
            }
        }
    }

    fn need(&self) -> Need {
        match self {
            BranchMethod::ListForgeBranches { .. }
            | BranchMethod::PlanMergedBranchDeletion { .. } => Need::ReadControlled(Reading::Only),
            BranchMethod::DeleteForgeBranches { .. } => Need::Control,
        }
    }
}
