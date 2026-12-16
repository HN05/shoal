use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Label {
    pub name: String,
    pub description: String,
    /// `#rrggbb`, or empty where the forge gives no color.
    pub color: String,
    pub exclusive: bool,
    pub source: LabelSource,
}

shoal_states::states!(LabelSource {
    Repository => "repository",
    /// From the organization or group that owns the repository.
    Inherited => "inherited",
});
