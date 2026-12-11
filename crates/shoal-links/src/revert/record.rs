use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::{create::PullOptions, reference::ItemRef, revert::MergeFacts};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};

use crate::operations::{LinkOperationKind, LinkOperations};

shoal_states::states! {
    /// Where a revert stands. Each state is recorded before the step it
    /// names starts.
    RevertState {
        /// The forge reverts the PR. Whether it made the revert is unknown
        /// until it answers.
        Asking => "asking",
        Creating => "creating",
        Preparing => "preparing",
        Reverting => "reverting",
        /// The revert's PR opens or is proposed, from which the revert no
        /// longer turns back.
        Opening => "opening",
        Finishing => "finishing",
        /// The workspace goes, since the revert failed or was cancelled
        /// before its commit was published.
        Removing => "removing",
    }
}

shoal_store::operation_lifecycle! {
    /// A revert of a merged PR. A revert ends in `Asking`, `Finishing` or
    /// `Removing`, which forgets its operation.
    pub RevertSteps(RevertState) of LinkOperations where kind = LinkOperationKind::Revert {
        Creating => Preparing, Removing;
        Preparing => Reverting, Removing;
        Reverting => Opening, Removing;
        Opening => Finishing;
    }
}

/// What a revert records: the PR it reverts, what its PR opens with, where
/// it was opened, and what its steps made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RevertRecord {
    pub pr: ItemRef,
    /// The space it was opened from, below which its workspace goes.
    pub from: SpaceId,
    /// The space whose scope it acts with: the root's for the user.
    pub scope: SpaceId,
    /// What its PR opens with. Its attachments are copies the revert keeps
    /// in `files` until it ends.
    pub options: PullOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<PathBuf>,
    /// What a revert with Git takes; none where the forge reverts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitRevert>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<SpaceId>,
    /// The workspace's HEAD once setup readied it, on which the revert
    /// commits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<CommitId>,
    /// The ID of the worker operation that carries it out, whose cancel
    /// cancels the revert and whose reports alone it takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    /// What its PR opening left: the PR's URL, or the approval request
    /// that proposes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened: Option<String>,
    /// Why it failed before its commit was published, which its end
    /// reports once the workspace is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cancelled: bool,
    /// A daemon that started after it began carries it out, so no caller
    /// follows its worker, and an alert reports its end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resumed: bool,
}

/// What a revert with Git takes: the workspace's ID and name, the branch it
/// starts from, the revert commit's message and what the merge left. The
/// ID is chosen when the revert begins, so a restart finds the workspace a
/// cut-off creation made, and the merge is read then, so a repeated revert
/// step reads nothing that could fail after the commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GitRevert {
    pub id: SpaceId,
    pub name: String,
    pub base: BranchName,
    pub message: String,
    pub merged: MergeFacts,
}
