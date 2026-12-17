use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::{action::Edit, create::PullOptions};
use shoal_ids::space_ids::SpaceId;

use crate::operations::{LinkOperationKind, LinkOperations};

shoal_states::states! {
    /// Each state is recorded before the step it names starts.
    PullOpeningState {
        Pushing => "pushing",
        /// From here the opening no longer turns back.
        Opening => "opening",
    }
}

shoal_store::operation_lifecycle! {
    pub PullOpeningSteps(PullOpeningState) of LinkOperations where kind = LinkOperationKind::PullOpening {
        Pushing => Opening;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PullOpeningRecord {
    pub workspace: SpaceId,
    /// The space whose scope the opening acts with: the root's for the user.
    pub scope: SpaceId,
    pub options: PullOptions,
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
    /// A repeated opening step finishes it instead of linking it as one that
    /// was open already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posted: Option<PostedPull>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PostedPull {
    pub number: u64,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfinished: Option<Edit>,
}
