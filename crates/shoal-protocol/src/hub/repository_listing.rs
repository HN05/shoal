//! The repositories the hub's machines register, as `shoal repo ls` lists
//! them: one entry per repository, matched by origin.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::directory::{HubView, RegisteredRepository};
use crate::{model::Repository, repository::by_origin::Grouped};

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

impl HubView {
    /// The repositories the other machines register, by machine and then
    /// name.
    pub fn repositories_elsewhere(&self) -> Vec<RepositoryElsewhere> {
        let directory = &self.directory;
        let mut listed: Vec<RepositoryElsewhere> = (directory.repositories.iter())
            .filter_map(|listed| {
                let machine = directory.machine(&listed.machine)?;
                Some(RepositoryElsewhere {
                    machine: machine.name.clone(),
                    machine_id: machine.id.to_string(),
                    registered: listed.repository.clone(),
                })
            })
            .collect();
        listed.sort_by(|a, b| (&a.machine, a.name()).cmp(&(&b.machine, b.name())));
        listed
    }
}

/// A repository `shoal repo ls` lists: this machine's registration of it,
/// if any, and the other joined machines'.
pub type RepositoryEntry = Grouped<Repository, RepositoryElsewhere>;

/// The repositories the caller sees on the hub's machines, one entry per
/// repository.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryListing {
    pub entries: Vec<RepositoryEntry>,
    /// This machine's name at the hub; none on a machine in no hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// Why the other machines' repositories are left out, while the hub
    /// cannot list them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_out: Option<String>,
}

#[cfg(test)]
mod tests;
