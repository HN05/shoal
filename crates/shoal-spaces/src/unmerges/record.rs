use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::state::SpaceOperationKind;
use shoal_refs::{BranchName, CommitId};

use crate::model::{Repository, UnmergePlan, Workspace};
use crate::space_operations::SpaceOperations;

shoal_states::states! {
    /// Where a workspace's unmerge stands. Each state after `Starting` is
    /// recorded before the step it names starts.
    UnmergeState {
        /// Its worker has yet to ask for a step, and nothing has changed.
        Starting => "starting",
        Replaying => "replaying",
        /// From here the unmerge no longer turns back: the default branch
        /// may have moved.
        Moving => "moving",
        Finishing => "finishing",
    }
}

shoal_store::operation_lifecycle! {
    /// A workspace's unmerge, which replays only where later commits
    /// follow the merge. It ends from any state, which forgets its
    /// operation.
    pub UnmergeSteps(UnmergeState) of SpaceOperations
    where kind = SpaceOperationKind::Unmerge {
        Starting => Replaying, Moving;
        Replaying => Moving;
        Moving => Finishing;
    }
}

/// What an unmerge records: the merge it undoes, as its start planned it,
/// what its steps found, whom its workers act as, and how it stands with
/// its worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UnmergeRecord {
    pub(crate) planned: PlannedUnmerge,
    /// The commit the default branch moves to, once known: the commit
    /// before the merge, or the last commit of the replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) target: Option<CommitId>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) replayed: u64,
    /// The space whose scope its workers act with: the root's for the user.
    pub(crate) scope: SpaceId,
    /// The ID of the worker attempt that carries it out, whose steps alone
    /// it takes; none until this daemon run reserves one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) worker: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) cancelled: bool,
    /// A daemon that started after it began carries it out, so no caller
    /// follows its worker, and an alert reports its end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) resumed: bool,
}

/// The merge an unmerge undoes and the default branch it undoes it in, as
/// its start found them under the repository's Git gate. The steps check
/// that the default branch still stands where they expect before each
/// effect, so a repeated step never undoes another merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlannedUnmerge {
    pub(crate) repository_id: RepositoryId,
    pub(crate) default_branch: BranchName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) checkout: Option<PathBuf>,
    pub(crate) merge: i64,
    pub(crate) branch: BranchName,
    pub(crate) source: CommitId,
    pub(crate) previous: CommitId,
    pub(crate) result: CommitId,
    pub(crate) tip: CommitId,
    /// The merged branch was gone, so the last step creates it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) branch_gone: bool,
}

impl PlannedUnmerge {
    pub(crate) fn of(plan: &UnmergePlan, branch_gone: bool) -> Self {
        Self {
            repository_id: plan.repo.id.clone(),
            default_branch: plan.default_branch.clone(),
            checkout: plan.checkout.clone(),
            merge: plan.merge,
            branch: plan.branch.clone(),
            source: plan.source.clone(),
            previous: plan.previous.clone(),
            result: plan.result.clone(),
            tip: plan.tip.clone(),
            branch_gone,
        }
    }

    /// The plan the Git steps take, in `workspace` of `repo` as they are
    /// recorded now.
    pub(crate) fn plan(&self, workspace: Workspace, repo: Repository) -> UnmergePlan {
        UnmergePlan {
            workspace,
            repo,
            default_branch: self.default_branch.clone(),
            checkout: self.checkout.clone(),
            merge: self.merge,
            branch: self.branch.clone(),
            source: self.source.clone(),
            previous: self.previous.clone(),
            result: self.result.clone(),
            tip: self.tip.clone(),
        }
    }

    /// The merge is the default branch's latest commit, so the default
    /// branch moves back without a replay.
    pub(crate) fn latest(&self) -> bool {
        self.tip == self.result
    }
}

fn is_zero(count: &u64) -> bool {
    *count == 0
}
