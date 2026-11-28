//! The issue a workspace is assigned.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Registration {
    pub url: crate::forge::items::reference::ItemRef,
    pub error: Option<String>,
}
