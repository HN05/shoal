//! The containers of the runner's CI jobs. forgejo-runner starts them
//! through the runtime's API, and Shoal finds them by the labels it gave
//! them, so it removes exactly a job's containers, with their volumes and
//! networks.
use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use serde::Deserialize;
use shoal_daemon_base::containers::{ContainerOwner, JOB_DAEMON_LABEL, JOB_SPACE_LABEL};
use shoal_ids::space_ids::SpaceId;

use super::engine::Engine;
use crate::{Leases, env::Environment, log};
use shoal_protocol::containers::ContainerRuntime;

/// The networks every runtime has, which no job removes.
const SHARED_NETWORKS: [&str; 4] = ["bridge", "host", "none", "podman"];

impl Leases {
    /// The `DOCKER_HOST` of the runtime that runs CI jobs' containers: the
    /// machine's runtime, else the first that serves its API here. None
    /// where no runtime does, since forgejo-runner starts containers only
    /// through the API.
    pub async fn job_container_host(&self) -> Option<String> {
        let engine = self.job_engine().await?;
        Some(engine.docker_host())
    }

    /// Remove the containers of the CI job in `space` that `owner` ran,
    /// with their volumes and networks.
    pub async fn remove_job_containers(
        &self,
        owner: &ContainerOwner,
        space: &SpaceId,
    ) -> Result<()> {
        let Some(engine) = self.job_engine().await else {
            return Ok(());
        };
        let listed = list(&engine).await?;
        let jobs = job_containers(&listed, owner);
        let Some(containers) = jobs.get(space) else {
            return Ok(());
        };
        remove(&engine, &Removal::of(containers)).await
    }

    /// Remove the containers that `owner` ran for a CI job that is no
    /// longer `live`, as a job whose daemon or runner crashed leaves them.
    pub async fn sweep_job_containers(
        &self,
        owner: &ContainerOwner,
        live: &HashSet<SpaceId>,
    ) -> Result<()> {
        let Some(engine) = self.job_engine().await else {
            return Ok(());
        };
        let listed = list(&engine).await?;
        for (space, containers) in job_containers(&listed, owner) {
            if live.contains(&space) {
                continue;
            }
            log!("runner: removing the containers the ended CI job in {space} left");
            remove(&engine, &Removal::of(&containers)).await?;
        }
        Ok(())
    }

    /// The API of the runtime that runs CI jobs' containers.
    async fn job_engine(&self) -> Option<Engine> {
        let configured = self.config.current().machine.containers.runtime;
        job_engine(configured, self.config.inherited()).await
    }
}

/// The API of `configured`, else of the first runtime that serves one here.
pub(super) async fn job_engine(
    configured: Option<ContainerRuntime>,
    environment: &Environment,
) -> Option<Engine> {
    let runtimes = match configured {
        Some(runtime) => vec![runtime],
        None => ContainerRuntime::ALL.to_vec(),
    };
    for runtime in runtimes {
        if let Some(engine) = Engine::reachable(runtime, environment).await {
            return Some(engine);
        }
    }
    None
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

/// What removing a job's containers deletes.
#[derive(Debug, Default, PartialEq)]
struct Removal {
    containers: Vec<String>,
    volumes: Vec<String>,
    networks: Vec<String>,
}

impl Removal {
    /// The `containers` with the named volumes they mount and the networks
    /// they joined, which forgejo-runner made for the job alone.
    fn of(containers: &[&Listed]) -> Self {
        let mut removal = Self::default();
        for container in containers {
            removal.containers.push(container.id.clone());
            let volumes = (container.mounts.iter())
                .filter(|mount| mount.kind == "volume")
                .filter_map(|mount| mount.name.clone());
            removal.volumes.extend(volumes);
            let networks = (container.network_settings.as_ref())
                .and_then(|settings| settings.networks.as_ref())
                .into_iter()
                .flat_map(|networks| networks.keys())
                .filter(|network| !SHARED_NETWORKS.contains(&network.as_str()));
            removal.networks.extend(networks.cloned());
        }
        for list in [&mut removal.volumes, &mut removal.networks] {
            list.sort();
            list.dedup();
        }
        removal
    }
}

/// Delete the containers of `removal`, then their volumes and networks,
/// which a container in use keeps.
async fn remove(engine: &Engine, removal: &Removal) -> Result<()> {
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
