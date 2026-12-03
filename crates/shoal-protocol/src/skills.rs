//! What `shoal skill ls` shows: this machine's content sources and the
//! skills in its AI tools' skill directories, each with where it came from.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::time::UnixTime;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillListing {
    pub sources: Vec<SourceStatus>,
    pub skills: Vec<SkillStatus>,
}

/// An enabled source with what the daemon last made of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SourceStatus {
    pub name: String,
    /// Its repository's URL or its directory.
    pub location: String,
    pub kinds: Vec<ContentKind>,
    /// When the daemon last fetched its repository; none for a directory,
    /// or before the first fetch succeeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fetch: Option<UnixTime>,
    /// Why its latest clone, fetch or read failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

states!(
    /// A kind of content a source supplies, each a table of its own.
    ContentKind {
        Skills => "skills",
    }
);

/// A skill in the AI tools' skill directories, or one that a clash keeps
/// out of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillStatus {
    pub name: String,
    pub origin: SkillOrigin,
    /// The AI tools whose skill directories hold it.
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SkillOrigin {
    /// Built into Shoal.
    Shoal,
    /// Installed from the source `source`.
    Source { source: String },
    /// Installed from a source Shoal cannot read now, which keeps it.
    Kept,
    /// Put there by the user; Shoal never changes it.
    Local,
    /// Supplied by more than one source, or by a source and Shoal, so
    /// Shoal installs it from none of the sources.
    Clash {
        sources: Vec<String>,
        /// Whether Shoal builds a skill of this name in, which it installs.
        built_in: bool,
    },
}

#[cfg(test)]
mod tests;
