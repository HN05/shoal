use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::leases::RefusalCode;
use shoal_protocol::approvals::ApprovalRequest;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct NotAcquired {
    pub acquired: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<RefusalCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<Box<ApprovalRequest>>,
}

impl NotAcquired {
    pub fn busy(code: Option<RefusalCode>, message: &str) -> Self {
        Self {
            acquired: false,
            code,
            message: Some(message.to_owned()),
            pool: None,
            resource: None,
            request: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Released {
    pub released: bool,
}
