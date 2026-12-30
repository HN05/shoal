//! How far the recorded conversion of a space is.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversionStatus {
    pub operation: i64,
    pub kind: ConversionKind,
    pub step: String,
    /// A stop keeps the agent down once the conversion ends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// None while a step of it runs or is about to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits: Option<ConversionWait>,
}

shoal_states::states! {
    /// What a conversion makes of the space.
    ConversionKind {
        ToWorkspace => "to_workspace",
        ToChat => "to_chat",
        ToAgent => "to_agent",
        ToMode => "to_mode",
        ToDirectory => "to_directory",
    }
}

shoal_states::states! {
    /// The event a conversion waits for.
    ConversionWait {
        Worktree => "worktree",
        Setup => "setup",
        /// The setup failed, which `shoal setup` retries.
        Repair => "repair",
        Turn => "turn",
    }
}
