//! What `shoal skill` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A bundled skill's instructions.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Skill {
    pub name: String,
    pub skill: String,
}
