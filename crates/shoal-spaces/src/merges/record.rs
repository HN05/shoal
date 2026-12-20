use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::routing::VouchedSpace;
use shoal_protocol::state::SpaceOperationKind;
use shoal_refs::{BranchName, CommitId};

use crate::forge::items::action::MergeMethod;
use crate::model::{MergeOptions, MergePlan, MergePush, MergedBranch, PulledBranch};
use crate::scope::Caller;
use crate::space_operations::SpaceOperations;
use crate::starts::waiting::scope_caller;

shoal_states::states! {
    /// Where a local merge stands. Each state is recorded before the step
    /// it names starts.
    MergeState {
        Merging => "merging",
        /// From here the merge no longer turns back: the default branch
        /// holds it.
        Pushing => "pushing",
    }
}

shoal_store::operation_lifecycle! {
    /// A local merge, which ends from either state and so forgets its
    /// operation.
    pub MergeSteps(MergeState) of SpaceOperations where kind = SpaceOperationKind::Merge {
        Merging => Pushing;
    }
}

/// What a local merge records: how it merges, whom its worker acts as, and
/// what its steps found.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MergeRecord {
    pub(crate) merge: MergeOptions,
    /// The space in whose scope it runs; the user's without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) scope_space_id: Option<SpaceId>,
    /// What the machine that runs that space vouched for it at the start,
    /// where another machine runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) vouched: Option<VouchedSpace>,
    /// The worker attempt that carries it out, whose cancel cancels the
    /// merge and whose reports alone it takes; none until this daemon run
    /// reserves one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) worker: Option<String>,
    /// What the merge execution of the latest attempt set out to merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) planned: Option<PlannedMerge>,
    /// What the default branch holds once the merge step had its effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) merged: Option<MergedBranch>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) cancelled: bool,
    /// A daemon that started after it began carries it out, so no caller
    /// follows its worker, and an alert reports its end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) resumed: bool,
}

impl MergeRecord {
    pub(crate) fn begun(merge: MergeOptions, caller: &Caller) -> Self {
        Self {
            merge,
            scope_space_id: caller.space_id.clone().unless_root(),
            vouched: caller.vouched.as_deref().cloned(),
            worker: None,
            planned: None,
            merged: None,
            cancelled: false,
            resumed: false,
        }
    }

    pub(crate) fn recorded_caller(&self) -> Caller {
        scope_caller(self.scope_space_id.clone(), self.vouched.clone())
    }

    /// Where the planned merge pushes the default branch.
    pub(crate) fn push(&self) -> Option<&MergePush> {
        self.planned.as_ref()?.push.as_ref()
    }
}

/// What a merge execution set out to merge, as its plan says, which tells
/// whether the default branch holds the merge once its worker is gone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlannedMerge {
    pub branch: BranchName,
    pub source: CommitId,
    pub method: MergeMethod,
    pub default_refresh: PulledBranch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<MergePush>,
}

impl PlannedMerge {
    pub fn of(plan: &MergePlan) -> Self {
        Self {
            branch: plan.branch.clone(),
            source: plan.source.clone(),
            method: plan.method,
            default_refresh: plan.default_refresh.clone(),
            push: plan.push.clone(),
        }
    }

    /// The merge of `workspace` that left the default branch at `tip`, as
    /// its execution would have reported it.
    pub fn landed_at(&self, workspace: &SpaceId, tip: CommitId) -> MergedBranch {
        let previous = &self.default_refresh.commit;
        MergedBranch {
            workspace_id: workspace.clone(),
            repository_id: self.default_refresh.repository_id.clone(),
            branch: self.branch.clone(),
            default_branch: self.default_refresh.branch.clone(),
            previous_commit: previous.clone(),
            updated: tip != *previous,
            fast_forward: self.method == MergeMethod::Merge && tip == self.source,
            commit: tip,
            method: self.method,
            default_refresh: self.default_refresh.clone(),
            pushed_to: None,
        }
    }
}
