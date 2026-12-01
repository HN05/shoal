use super::{Forwarding, Target};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Requests about chats.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChatMethod {
    /// `root_dir`, where a chat without a repository runs, prepared as
    /// registering a repository prepares it.
    ChatRoot,
}

/// The answer to [`ChatMethod::ChatRoot`].
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ChatRoot {
    pub path: std::path::PathBuf,
}

impl ChatMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ChatRoot => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ChatRoot => true,
        }
    }
}

impl ChatMethod {
    /// `root_dir` is the caller's machine's.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::ChatRoot => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::ChatRoot => None,
        }
    }
}
