use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_states::states;

use super::{ActionSpecification, ApprovalRequest, PermissionKey};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ActionProposal {
    pub requester: SpaceId,
    pub key: PermissionKey,
    pub specification: ActionSpecification,
    pub usage: ApprovalUse,
}

states!(ApprovalUse {
    Check => "check",
    Take => "take",
});

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActionDecision {
    Approved,
    Withheld(Box<ApprovalRequest>),
}
