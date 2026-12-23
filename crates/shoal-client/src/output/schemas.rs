//! What `shoal view --schema` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::Schema;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PathSchemas {
    /// One per path, siblings apart.
    pub schemas: Vec<PathSchema>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PathSchema {
    #[serde(flatten)]
    pub schema: Schema,
    /// The commands that take the path as an argument. Each checks the
    /// caller's permission when it runs, whatever is listed here.
    pub commands: Vec<PathCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PathCommand {
    /// Its words after `shoal`, such as `view` or `review request`.
    pub command: String,
    pub effect: Effect,
}

/// Whether a command only reads or may change something. An action lists
/// what it touches and asks before it acts on a set, as
/// [Confirmations](../../../../docs/design/cli.md#confirmations) says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Read,
    Action,
}
