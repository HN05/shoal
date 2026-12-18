use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::containers::JobContainerRemoval;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// A CI job the runner ran in containers, by its space. It outlives the
    /// job's claim and workspace until its containers are gone, so it names
    /// no space the store would remove it with.
    pub(crate) ContainerJobKind(StoredContainerJob) kind ci_container_jobs {
        fn key(job: &StoredContainerJob) -> Key {
            Key::new(job.space_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = ContainerJobWriter;
    samples = tests::jobs();
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredContainerJob {
    space_id: SpaceId,
    docker_host: String,
    removal: Option<StoredRemoval>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StoredRemoval {
    containers: Vec<String>,
    volumes: Vec<String>,
    networks: Vec<String>,
}

/// A CI job the runner ran in containers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerJob {
    pub space: SpaceId,
    /// The `DOCKER_HOST` of the API it started its containers on.
    pub docker_host: String,
    /// What removing its containers deletes, as far as Shoal has seen them,
    /// recorded while they run and before a removal deletes anything: once
    /// the containers go, nothing else names their volumes and networks.
    pub removal: Option<JobContainerRemoval>,
}

impl ContainerJob {
    /// The job, whose removal also deletes `more`.
    #[must_use]
    pub fn removing(self, more: JobContainerRemoval) -> Self {
        let removal = self.removal.unwrap_or_default().merged(more);
        Self {
            removal: Some(removal),
            ..self
        }
    }
}

impl StoredContainerJob {
    fn of(job: &ContainerJob) -> Self {
        Self {
            space_id: job.space.clone(),
            docker_host: job.docker_host.clone(),
            removal: job.removal.as_ref().map(|removal| StoredRemoval {
                containers: removal.containers.clone(),
                volumes: removal.volumes.clone(),
                networks: removal.networks.clone(),
            }),
        }
    }

    fn job(&self) -> ContainerJob {
        ContainerJob {
            space: self.space_id.clone(),
            docker_host: self.docker_host.clone(),
            removal: self.removal.as_ref().map(|removal| JobContainerRemoval {
                containers: removal.containers.clone(),
                volumes: removal.volumes.clone(),
                networks: removal.networks.clone(),
            }),
        }
    }
}

/// Record `job`, replacing what was recorded of it.
pub(crate) fn put(tx: &Write<'_>, job: &ContainerJob) -> Result<()> {
    tx.put(&ContainerJobWriter::new(), StoredContainerJob::of(job));
    Ok(())
}

/// The job in `space`, if it ran in containers whose removal has not
/// finished.
pub(crate) fn get(state: &State, space: &SpaceId) -> Option<ContainerJob> {
    (state.get::<ContainerJobKind>(&Key::new(space.as_str()))).map(StoredContainerJob::job)
}

/// Every job whose containers' removal has not finished.
pub(crate) fn all(state: &State) -> Vec<ContainerJob> {
    (state.all::<ContainerJobKind>())
        .map(StoredContainerJob::job)
        .collect()
}

/// Forget the job in `space`, whose containers are gone.
pub(crate) fn forget(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    tx.remove(&ContainerJobWriter::new(), &Key::new(space.as_str()));
    Ok(())
}

#[cfg(test)]
mod tests;
