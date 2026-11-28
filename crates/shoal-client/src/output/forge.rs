//! What `shoal forge` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::outputs;

/// The forge's JSON response to `shoal forge api`, as it sent it.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ApiResponse(pub serde_json::Value);

outputs!(ApiResponse);
