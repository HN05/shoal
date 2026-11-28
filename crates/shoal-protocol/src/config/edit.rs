//! An edit of a config file, which a request carries.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One key to set, or to remove when `value` is `None`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Change {
    pub key: String,
    pub value: Option<String>,
}
