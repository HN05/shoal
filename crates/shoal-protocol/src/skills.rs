use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::time::UnixTime;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillListing {
    pub sources: Vec<SourceStatus>,
    pub skills: Vec<SkillStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SourceStatus {
    pub name: String,
    pub location: String,
    pub kinds: Vec<ContentKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fetch: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

states!(
    ContentKind {
        Skills => "skills",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillStatus {
    pub name: String,
    pub origin: SkillOrigin,
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SkillOrigin {
    Shoal,
    Source {
        source: String,
    },
    /// Installed from a source Shoal cannot read now, which keeps it.
    Kept,
    Local,
    Clash {
        sources: Vec<String>,
        built_in: bool,
    },
}

#[cfg(test)]
mod tests;
