//! The containers of the runner's CI jobs. forgejo-runner starts them
//! through the runtime's API, and Shoal finds them by the labels it gave
//! them, so it removes exactly a job's containers, with their volumes and
//! networks.
use std::{collections::HashMap, time::Duration};

use anyhow::{Context, Result};
use serde::Deserialize;
use shoal_daemon_base::containers::{
    ContainerOwner, JOB_DAEMON_LABEL, JOB_SPACE_LABEL, JobContainerRemoval, JobRuntime,
};
use shoal_ids::space_ids::SpaceId;

use super::engine::Engine;
use crate::{Leases, log};
use shoal_protocol::containers::ContainerRuntime;

/// The networks every runtime has, which no job removes.
const SHARED_NETWORKS: [&str; 4] = ["bridge", "host", "none", "podman"];

/// How long each request about CI jobs' containers may take: generous,
/// since a container's deletion waits for it to stop, but bounded, so an
/// API that stops answering never holds up the runner.
const JOB_REQUEST_LIMIT: Duration = Duration::from_secs(120);

impl Leases {
    /// The runtime that runs CI jobs' containers: the machine's runtime, else the first that serves its API here. None
    /// where no runtime does, since forgejo-runner starts containers only
    /// through the API.
    pub async fn job_runtime(&self) -> Option<JobRuntime> {
        let configured = self.config.current().machine.containers.runtime;
        let runtimes = match configured {
            Some(runtime) => vec![runtime],
            None => ContainerRuntime::ALL.to_vec(),
        };
        for runtime in runtimes {
            if let Some(engine) = Engine::reachable(runtime, self.config.inherited()).await {
                let mode = engine.mode().await;
                let docker_host = engine.docker_host();
                return Some(JobRuntime {
                    runtime,
                    docker_host,
                    mode,
                });
            }
        }
        None
    }

    /// What removing the containers of the CI job in `space` that `owner`
    /// ran on the API at `docker_host` deletes, by what it lists now.
    pub async fn job_container_removal(
        &self,
        docker_host: &str,
        owner: &ContainerOwner,
        space: &SpaceId,
    ) -> Result<JobContainerRemoval> {
        bounded(async {
            let engine = Engine::at(docker_host).await?;
            let listed = list(&engine).await?;
            let jobs = job_containers(&listed, owner);
            Ok(jobs
                .get(space)
                .map_or_else(Default::default, |containers| removal_of(containers)))
        })
        .await
    }

    /// The image the CI job in `space` that `owner` runs on the API at
    /// `docker_host` runs its steps in, as the job named it, once its
    /// container exists.
    pub async fn job_image(
        &self,
        docker_host: &str,
        owner: &ContainerOwner,
        space: &SpaceId,
    ) -> Result<Option<String>> {
        bounded(async {
            let engine = Engine::at(docker_host).await?;
            let listed = list(&engine).await?;
            let jobs = job_containers(&listed, owner);
            let job = (jobs.get(space)).and_then(|containers| job_container(containers));
            Ok(job.map(|container| container.image.clone()))
        })
        .await
    }

    /// The spaces of the CI jobs that `owner` ran whose containers a
    /// runtime that serves its API here lists, running or not, with the
    /// `DOCKER_HOST` of that API. A runtime that cannot list them is logged
    /// and left out, so the others' still count.
    pub async fn job_container_spaces(&self, owner: &ContainerOwner) -> Vec<(String, SpaceId)> {
        let mut spaces = Vec::new();
        for runtime in ContainerRuntime::ALL {
            let Some(engine) = Engine::reachable(runtime, self.config.inherited()).await else {
                continue;
            };
            match bounded(list(&engine)).await {
                Ok(listed) => {
                    let jobs = job_containers(&listed, owner).into_keys();
                    spaces.extend(jobs.map(|space| (engine.docker_host(), space)));
                }
                Err(error) => log!("runner: the containers {runtime} lists: {error:#}"),
            }
        }
        spaces
    }

    /// Delete the containers of `removal` on the API at `docker_host`, then
    /// their volumes and networks.
    pub async fn remove_job_containers(
        &self,
        docker_host: &str,
        removal: &JobContainerRemoval,
    ) -> Result<()> {
        bounded(async {
            let engine = Engine::at(docker_host).await?;
            remove(&engine, removal).await
        })
        .await
    }
}

/// `request`, which fails once it outlasts [`JOB_REQUEST_LIMIT`].
async fn bounded<T>(request: impl Future<Output = Result<T>>) -> Result<T> {
    (tokio::time::timeout(JOB_REQUEST_LIMIT, request).await).with_context(|| {
        format!(
            "the container API did not answer within {} seconds",
            JOB_REQUEST_LIMIT.as_secs()
        )
    })?
}

/// The IDs of the running containers of each CI job `owner` ran, by the
/// job's space.
pub(super) async fn running_job_containers(
    engine: &Engine,
    owner: &ContainerOwner,
) -> Result<Vec<(SpaceId, Vec<String>)>> {
    let listed = list(engine).await?;
    let running = |container: &&Listed| container.state == "running";
    Ok((job_containers(&listed, owner).into_iter())
        .map(|(space, containers)| {
            let ids = containers.into_iter().filter(running);
            (space, ids.map(|container| container.id.clone()).collect())
        })
        .collect())
}

/// Every container, running or not.
async fn list(engine: &Engine) -> Result<Vec<Listed>> {
    let listed = engine.get("/containers/json?all=true").await?;
    Ok(listed.unwrap_or_default())
}

/// One container of `GET /containers/json`.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Listed {
    #[serde(rename = "Id")]
    id: String,
    /// Its names, each after a `/`.
    #[serde(rename = "Names", default)]
    names: Vec<String>,
    #[serde(rename = "Labels", default)]
    labels: Option<HashMap<String, String>>,
    #[serde(rename = "State", default)]
    state: String,
    /// The image it was created from, as its creator named it.
    #[serde(rename = "Image", default)]
    image: String,
    #[serde(rename = "Mounts", default)]
    mounts: Vec<Mount>,
    #[serde(rename = "NetworkSettings", default)]
    network_settings: Option<NetworkSettings>,
}

#[derive(Debug, Clone, Deserialize)]
struct Mount {
    #[serde(rename = "Type", default)]
    kind: String,
    #[serde(rename = "Name", default)]
    name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct NetworkSettings {
    #[serde(rename = "Networks", default)]
    networks: Option<HashMap<String, serde_json::Value>>,
}

impl Listed {
    fn label(&self, name: &str) -> Option<&str> {
        let labels = self.labels.as_ref()?;
        labels.get(name).map(String::as_str)
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        (self.names.iter()).map(|name| name.strip_prefix('/').unwrap_or(name))
    }

    /// What removing it deletes: it, with the named volumes it mounts and
    /// the networks it joined, which forgejo-runner made for the job alone.
    fn removal(&self) -> JobContainerRemoval {
        let volumes = (self.mounts.iter())
            .filter(|mount| mount.kind == "volume")
            .filter_map(|mount| mount.name.clone());
        let networks = (self.network_settings.as_ref())
            .and_then(|settings| settings.networks.as_ref())
            .into_iter()
            .flat_map(|networks| networks.keys())
            .filter(|network| !SHARED_NETWORKS.contains(&network.as_str()));
        JobContainerRemoval {
            containers: vec![self.id.clone()],
            volumes: volumes.collect(),
            networks: networks.cloned().collect(),
        }
    }

    /// Whether no Shoal job's label marks it, as a step's container.
    fn unlabelled(&self) -> bool {
        self.label(JOB_SPACE_LABEL).is_none()
    }
}

/// The containers of each CI job `owner` ran, by the job's space: those
/// labelled with it, and those named after one of them, such as a step's
/// `docker://` container, which forgejo-runner starts without the labels.
fn job_containers<'a>(
    listed: &'a [Listed],
    owner: &ContainerOwner,
) -> HashMap<SpaceId, Vec<&'a Listed>> {
    let mut jobs: HashMap<SpaceId, Vec<&Listed>> = HashMap::new();
    let mut named: Vec<(String, SpaceId)> = Vec::new();
    for container in listed {
        if container.label(JOB_DAEMON_LABEL) != Some(owner.as_str()) {
            continue;
        }
        let Some(space) = container.label(JOB_SPACE_LABEL) else {
            continue;
        };
        let space = SpaceId::from(space.to_owned());
        named.extend(
            container
                .names()
                .map(|name| (format!("{name}_"), space.clone())),
        );
        jobs.entry(space).or_default().push(container);
    }
    for container in listed.iter().filter(|container| container.unlabelled()) {
        let job = (container.names())
            .find_map(|name| named.iter().find(|(prefix, _)| name.starts_with(prefix)));
        if let Some((_, space)) = job {
            jobs.entry(space.clone()).or_default().push(container);
        }
    }
    jobs
}

/// The container of a job's `containers` its steps run in: the one no other
/// is named after, as its services and its steps' containers are.
fn job_container<'a>(containers: &[&'a Listed]) -> Option<&'a Listed> {
    let named_after = |container: &Listed, other: &Listed| {
        (container.names()).any(|name| {
            (other.names()).any(|prefix| {
                name.strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('_'))
            })
        })
    };
    let own =
        |container: &&&Listed| !(containers.iter()).any(|other| named_after(container, other));
    containers.iter().find(own).copied()
}

/// What removing `containers` deletes, each once.
fn removal_of(containers: &[&Listed]) -> JobContainerRemoval {
    (containers.iter())
        .map(|container| container.removal())
        .fold(JobContainerRemoval::default(), JobContainerRemoval::merged)
}

/// Delete the containers of `removal`, then their volumes and networks,
/// which a container in use keeps.
async fn remove(engine: &Engine, removal: &JobContainerRemoval) -> Result<()> {
    for id in &removal.containers {
        let path = format!("/containers/{id}?force=true&v=true");
        engine
            .delete(&path)
            .await
            .context("remove a CI job's container")?;
    }
    for volume in &removal.volumes {
        let path = format!("/volumes/{}", encoded(volume));
        engine
            .delete(&path)
            .await
            .context("remove a CI job's volume")?;
    }
    for network in &removal.networks {
        let path = format!("/networks/{}", encoded(network));
        engine
            .delete(&path)
            .await
            .context("remove a CI job's network")?;
    }
    Ok(())
}

fn encoded(name: &str) -> String {
    shoal_core::percent::encoded(name.as_bytes())
}

#[cfg(test)]
mod tests;
