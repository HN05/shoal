use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::directory::{HubView, RegisteredRepository};
use crate::{
    model::Repository,
    repository::{OriginKey, by_origin::Grouped},
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryElsewhere {
    pub machine: String,
    pub machine_id: String,
    #[serde(flatten)]
    pub registered: RegisteredRepository,
}

impl RepositoryElsewhere {
    pub fn name(&self) -> &str {
        &self.registered.repository.name
    }

    pub fn source(&self) -> &str {
        let repository = &self.registered.repository;
        (repository.url.as_deref())
            .or(repository.origin.as_ref().map(OriginKey::as_str))
            .unwrap_or(&repository.name)
    }
}

impl HubView {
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

pub type RepositoryEntry = Grouped<Repository, RepositoryElsewhere>;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryListing {
    pub entries: Vec<RepositoryEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_out: Option<String>,
}

#[cfg(test)]
mod tests;
