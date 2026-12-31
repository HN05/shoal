//! What a worktree's home and its replicas send each other to keep their
//! files in step. `docs/design/spaces.md` (File sync) says how.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The home's sequence number of the change set that last wrote a file.
pub type Version = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileMode {
    Regular,
    Executable,
    Symlink,
}

/// A file's content as Git stores it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Blob {
    pub id: String,
    pub mode: FileMode,
}

/// A blob with its bytes, which the receiving copy stores.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlobBytes {
    pub blob: Blob,
    #[serde(with = "serde_bytes")]
    #[schemars(with = "Vec<u8>")]
    pub bytes: Vec<u8>,
}

/// A file at a version, absent when deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SentFile {
    pub path: String,
    pub version: Version,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<BlobBytes>,
}

/// A replica's change of one file, based on the version it last took.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SentChange {
    pub path: String,
    pub based_on: Version,
    /// None for a deletion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<BlobBytes>,
}

/// One round of a replica: what changed there since it last took the
/// home's files, and how far it took them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct SyncRequest {
    pub seen: Version,
    /// The files the replica held back an update of, which the home sends
    /// again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held_back: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<SentChange>,
    /// The home sends every file it holds, as to a replica made before its
    /// copies synced.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum SentOutcome {
    Applied {
        path: String,
        version: Version,
    },
    /// The home kept its own file, which comes with the outcome.
    SetAside {
        file: SentFile,
    },
}

impl SentOutcome {
    pub fn path(&self) -> &str {
        match self {
            Self::Applied { path, .. } => path,
            Self::SetAside { file } => &file.path,
        }
    }
}

/// The home's answer to a round: each change's outcome, and each file
/// written since what the replica has seen.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct SyncAnswer {
    pub seq: Version,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outcomes: Vec<SentOutcome>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub updates: Vec<SentFile>,
}

/// A destination's acknowledgment that it applied the home's changes up to
/// `seen`, but for the files it held back.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct SyncAcked {
    pub seen: Version,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_applied: Vec<String>,
}
