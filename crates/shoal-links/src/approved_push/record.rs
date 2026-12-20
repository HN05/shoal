use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::PushSpecification;

use crate::operations::{LinkOperationKind, LinkOperations};

shoal_states::states! {
    /// Each state is recorded before the step it names starts.
    ApprovedPushState {
        Pushing => "pushing",
        /// The remote has the approved push, so the push no longer turns
        /// back.
        Deciding => "deciding",
    }
}

shoal_store::operation_lifecycle! {
    pub ApprovedPushSteps(ApprovedPushState) of LinkOperations where kind = LinkOperationKind::ApprovedPush {
        Pushing => Deciding;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ApprovedPushRecord {
    pub workspace: SpaceId,
    /// The key of the approval request whose push this is.
    pub approval: String,
    /// What the approval binds, which every attempt pushes, whatever the
    /// workspace's branch has become.
    pub push: PushSpecification,
    /// Its operation's ID until assignment, then the worker attempt that
    /// carries it out, whose reports alone it takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cancelled: bool,
}
