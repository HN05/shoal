//! What `shoal shell` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::outputs;

/// A script for the shell to evaluate.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Script {
    pub script: String,
}

outputs!(Script);
