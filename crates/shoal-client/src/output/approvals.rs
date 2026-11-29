//! What `shoal approvals` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::approvals::ApprovalRequest;

use crate::output::outputs;

/// What `shoal approvals` prints: the request it shows or decides, or the
/// requests it lists.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Approvals {
    Request(Box<ApprovalRequest>),
    Requests(Vec<ApprovalRequest>),
}

impl From<ApprovalRequest> for Approvals {
    fn from(request: ApprovalRequest) -> Self {
        Self::Request(Box::new(request))
    }
}

impl From<Vec<ApprovalRequest>> for Approvals {
    fn from(requests: Vec<ApprovalRequest>) -> Self {
        Self::Requests(requests)
    }
}

outputs!(Approvals);
