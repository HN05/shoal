//! What `shoal repo` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use std::path::PathBuf;

use shoal_protocol::model::RepositoryRemoval;

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct LocalConfig {
    pub path: PathBuf,
    /// Unset while the file does not exist.
    pub toml: Option<String>,
}

/// A repository `shoal repo rm` removed, on the machine it names, none
/// for this one.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct RemovedRepository {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(flatten)]
    pub removal: RepositoryRemoval,
}
