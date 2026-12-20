use std::path::PathBuf;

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
    /// For a source that gives instructions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<InstructionsStatus>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InstructionsStatus {
    /// The tools whose instruction files hold the source's section.
    pub tools: Vec<String>,
    /// The source's instruction files, without `.md`, that match no tool
    /// on the machine and that no file in use includes.
    pub unused: Vec<String>,
}

states!(
    ContentKind {
        Skills => "skills",
        Instructions => "instructions",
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
    KeptFromUnreadableSource,
    Local,
    Clash {
        sources: Vec<String>,
        built_in: bool,
    },
}

/// What `shoal skill add` or `rm` asks of a skill source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillChange {
    /// The source to change, which `--source` or a picker names; the
    /// daemon chooses without it where it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Whether an added skill replaces one of its name that the source
    /// holds.
    #[serde(default, skip_serializing_if = "Replacing::is_ask")]
    pub replace: Replacing,
    pub edit: SkillEdit,
}

/// Whether a change may replace a skill the source holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "replace", rename_all = "snake_case")]
pub enum Replacing {
    /// Answer with the diff first.
    #[default]
    Ask,
    /// Whatever the diff, as `--yes` gives.
    Any,
    /// Only with the diff whose digest the caller accepted, which a source
    /// or skill that changed meanwhile no longer has.
    Accepted { diff: String },
}

impl Replacing {
    pub fn is_ask(&self) -> bool {
        *self == Self::Ask
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "snake_case")]
pub enum SkillEdit {
    Add {
        /// A Markdown file, which becomes the skill's `SKILL.md`, or a
        /// folder that holds one, by absolute path.
        path: PathBuf,
        /// The name the frontmatter lacks.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The description the frontmatter lacks.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
    },
    Remove {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum SkillChangeOutcome {
    /// Several sources could take the change and none is the default, so
    /// the caller names one of these.
    ChooseSource {
        sources: Vec<String>,
    },
    /// The source holds a skill of that name, which the skill replaces once
    /// the caller agrees to this diff, sending back `accept` as the digest
    /// it accepted.
    ConfirmReplace {
        source: String,
        name: String,
        diff: String,
        accept: String,
    },
    Changed(SkillChanged),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillChanged {
    pub source: String,
    pub name: String,
    pub change: SkillChangeKind,
    /// The commit pushed to a Git source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The skill directories that held the added folder as a local skill,
    /// where Shoal now manages it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adopted: Vec<PathBuf>,
}

states!(
    SkillChangeKind {
        Added => "added",
        Updated => "updated",
        Removed => "removed",
        Unchanged => "unchanged",
    }
);

#[cfg(test)]
mod tests;
