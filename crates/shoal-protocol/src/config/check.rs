use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::repo::ConfigLayer;

/// Where the repository layers of a target live, which a check reads on
/// the caller's machine; the global files are always the caller's own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigFiles {
    /// The worktree or checkout whose committed file is a layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
    /// The repository directory whose local config is a layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<PathBuf>,
}

/// What a check of config files found, file by file, and in the settings
/// the repository layers combine into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigCheck {
    pub files: Vec<FileCheck>,
    /// The repository layers over the global files; absent without
    /// repository layers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combined: Option<Outcome>,
}

impl ConfigCheck {
    pub fn is_valid(&self) -> bool {
        let outcomes = self.files.iter().map(|file| &file.outcome);
        outcomes
            .chain(&self.combined)
            .all(|outcome| *outcome == Outcome::Valid)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileCheck {
    pub layer: FileLayer,
    pub path: PathBuf,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// The layers that come from a file, which a check reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileLayer {
    SharedConfig,
    GlobalConfig,
    WorktreeFile,
    SharedRepository,
    LocalConfig,
}

impl From<FileLayer> for ConfigLayer {
    fn from(layer: FileLayer) -> Self {
        match layer {
            FileLayer::SharedConfig => Self::SharedConfig,
            FileLayer::GlobalConfig => Self::GlobalConfig,
            FileLayer::WorktreeFile => Self::WorktreeFile,
            FileLayer::SharedRepository => Self::SharedRepository,
            FileLayer::LocalConfig => Self::LocalConfig,
        }
    }
}

impl std::fmt::Display for FileLayer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        ConfigLayer::from(*self).fmt(formatter)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    Valid,
    /// The error names the key or line where the file states it.
    Invalid {
        error: String,
    },
    /// A file it combines with is invalid, so its own check would report
    /// that file's error again or one that error causes.
    Unchecked,
}

#[cfg(test)]
mod tests;
