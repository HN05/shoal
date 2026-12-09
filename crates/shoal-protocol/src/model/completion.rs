use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;

/// A file a completion handed back: the record of Shoal's copy, which tells a
/// changed file from the one handed back before, and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HandedBack {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Completion {
    pub head: CommitId,
    pub cleanup: bool,
    #[serde(default)]
    pub integrated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<HandedBack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub error: Option<String>,
}
