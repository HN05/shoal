use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::{action::Edit, create::PullOptions};
use shoal_ids::space_ids::SpaceId;

use crate::operations::{LinkOperationKind, LinkOperations};

shoal_states::states! {
    /// Where a PR opening stands. Each state is recorded before the step
    /// it names starts.
    PullOpeningState {
        /// The checks that may refuse the PR run, then the branch's push.
        Pushing => "pushing",
        /// The PR opens, is linked or is proposed, from which the opening
        /// no longer turns back.
        Opening => "opening",
    }
}

shoal_store::operation_lifecycle! {
    /// `shoal pr open`'s push and PR opening. It ends in either state,
    /// which forgets its operation.
    pub PullOpeningSteps(PullOpeningState) of LinkOperations where kind = LinkOperationKind::PullOpening {
        Pushing => Opening;
    }
}

/// What a PR opening records: the workspace whose branch it pushes, what
/// its PR opens with, and who asked for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PullOpeningRecord {
    pub workspace: SpaceId,
    /// The space whose scope it acts with: the root's for the user.
    pub scope: SpaceId,
    /// What its PR opens with. It reads the files they attach when the PR
    /// opens.
    pub options: PullOptions,
    /// The `push` permission holds the push for the user, as the push step
    /// found, so the opening proposes the push.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub push_held: bool,
    /// Its operation's ID until assignment, then the worker attempt that
    /// carries it out, whose reports alone it takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cancelled: bool,
    /// A daemon that started after it began carries it out, so no caller
    /// follows its worker, and an alert reports its end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resumed: bool,
    /// The PR it posted, which a repeated opening step finishes instead of
    /// linking it as one that was open already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posted: Option<PostedPull>,
}

/// A PR as the forge took it when a PR opening posted it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PostedPull {
    pub number: u64,
    /// The description it was asked with, which the opening checks for
    /// warnings.
    pub body: String,
    /// The edit that gives it what its forge takes only after posting, such
    /// as labels, until the forge took the edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfinished: Option<Edit>,
}
