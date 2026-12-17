use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::{create::PullOptions, reference::ItemRef, revert::MergeFacts};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};

use crate::operations::{LinkOperationKind, LinkOperations};

shoal_states::states! {
    /// Each state is recorded before the step it names starts.
    RevertState {
        /// Whether the forge made the revert is unknown until it answers.
        Asking => "asking",
        Creating => "creating",
        Preparing => "preparing",
        Reverting => "reverting",
        /// From here the revert no longer turns back.
        Opening => "opening",
        Finishing => "finishing",
        Removing => "removing",
    }
}

shoal_store::operation_lifecycle! {
    /// A revert ends in `Asking`, `Finishing` or `Removing`, which forgets
    /// its operation.
    pub RevertSteps(RevertState) of LinkOperations where kind = LinkOperationKind::Revert {
        Creating => Preparing, Removing;
        Preparing => Reverting, Removing;
        Reverting => Opening, Removing;
        Opening => Finishing;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RevertRecord {
    pub pr: ItemRef,
    pub from: SpaceId,
    /// The space whose scope the revert acts with: the root's for the user.
    pub scope: SpaceId,
    pub options: PullOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitRevert>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<CommitId>,
    /// The operation ID until assignment, then the current worker attempt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened: Option<String>,
    /// Why the revert failed before its commit was published, which its end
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

/// The ID is chosen when the revert begins, so a restart finds the workspace
/// a cut-off creation made, and the merge is read then, so a repeated revert
/// step reads nothing that could fail after the commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GitRevert {
    pub id: SpaceId,
    pub name: String,
    pub base: BranchName,
    pub message: String,
    pub merged: MergeFacts,
}
