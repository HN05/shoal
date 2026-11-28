//! What `shoal repo` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use std::path::PathBuf;

use shoal_protocol::{
    hub::directory::RegisteredRepository,
    model::{Repository, RepositoryRemoval},
};

use crate::output::outputs;

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct LocalConfig {
    pub path: PathBuf,
    /// Unset while the file does not exist.
    pub toml: Option<String>,
}

/// A repository `shoal repo ls` lists: this machine's, or another joined
/// machine's, which names its `machine`.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ListedRepository {
    Here(Repository),
    Elsewhere(RepositoryElsewhere),
}

/// A repository another joined machine registers, as the hub lists it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryElsewhere {
    /// The machine's name.
    pub machine: String,
    pub machine_id: String,
    #[serde(flatten)]
    pub registered: RegisteredRepository,
}

impl RepositoryElsewhere {
    pub fn name(&self) -> &str {
        &self.registered.repository.name
    }

    /// Where it is cloned from, or its name where it has no origin.
    pub fn source(&self) -> &str {
        let repository = &self.registered.repository;
        (repository.url.as_deref())
            .or(repository.origin.as_deref())
            .unwrap_or(&repository.name)
    }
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

outputs!(
    LocalConfig,
    ListedRepository,
    RepositoryElsewhere,
    RemovedRepository
);
