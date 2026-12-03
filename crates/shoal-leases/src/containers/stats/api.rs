//! What each workspace's running containers use, as the runtime's Engine
//! API reads them: one listing of the containers Compose labelled, then a
//! stats sample of each.
use std::collections::HashMap;

use anyhow::{Result, anyhow};
use futures_util::{StreamExt, stream};
use serde::Deserialize;
use shoal_daemon_base::containers::ContainerUsage;
use shoal_ids::space_ids::SpaceId;

use super::{PROJECT_LABEL, sample};
use crate::containers::engine::Engine;
use shoal_protocol::containers::ContainerProject;

/// How many containers are sampled at once. Each sample waits for a
/// second reading, a second apart on Docker, so they overlap.
const SAMPLED_AT_ONCE: usize = 16;

/// What the running containers of each of `projects` use, as `engine` reads
/// them.
pub(super) async fn read(
    engine: &Engine,
    projects: &[ContainerProject],
) -> Vec<(SpaceId, Result<ContainerUsage>)> {
    let containers = match running_containers(engine, projects).await {
        Ok(containers) => containers,
        Err(error) => {
            return (projects.iter())
                .map(|project| (project.workspace_id.clone(), Err(anyhow!("{error:#}"))))
                .collect();
        }
    };
    let all = containers.iter().flat_map(|(_, ids)| ids.iter().cloned());
    let samples = sample_each(engine, all.collect()).await;
    (containers.into_iter())
        .map(|(project, ids)| (project.workspace_id.clone(), project_usage(&ids, &samples)))
        .collect()
}

/// Each of `projects` with the IDs of its running containers.
async fn running_containers<'a>(
    engine: &Engine,
    projects: &'a [ContainerProject],
) -> Result<Vec<(&'a ContainerProject, Vec<String>)>> {
    let listed: Vec<Listed> = engine.get(&listing_path()).await?.unwrap_or_default();
    Ok((projects.iter())
        .map(|project| (project, project_containers(&listed, &project.project)))
        .collect())
}

/// What each of `containers` uses, by its ID.
async fn sample_each(
    engine: &Engine,
    containers: Vec<String>,
) -> HashMap<String, Result<ContainerUsage>> {
    stream::iter(containers)
        .map(|id| {
            let engine = engine.clone();
            async move {
                let usage = container_usage(&engine, &id).await;
                (id, usage)
            }
        })
        .buffer_unordered(SAMPLED_AT_ONCE)
        .collect()
        .await
}

/// What a project's `containers` use together, as `samples` read them, or
/// why one could not be read.
fn project_usage(
    containers: &[String],
    samples: &HashMap<String, Result<ContainerUsage>>,
) -> Result<ContainerUsage> {
    (containers.iter()).try_fold(ContainerUsage::default(), |total, id| {
        let usage = (samples[id].as_ref()).map_err(|error| anyhow!("{error:#}"))?;
        Ok(ContainerUsage {
            cpu_percent: total.cpu_percent + usage.cpu_percent,
            memory_bytes: total.memory_bytes.saturating_add(usage.memory_bytes),
        })
    })
}

/// What container `id` uses, or nothing once it has gone.
async fn container_usage(engine: &Engine, id: &str) -> Result<ContainerUsage> {
    let path = format!("/containers/{id}/stats?stream=false");
    let sample = engine.get::<sample::Sample>(&path).await?;
    Ok(sample.as_ref().map(sample::usage).unwrap_or_default())
}

/// One running container of `GET /containers/json`.
#[derive(Deserialize)]
struct Listed {
    #[serde(rename = "Id")]
    id: String,
    #[serde(rename = "Labels", default)]
    labels: Option<HashMap<String, String>>,
}

/// The request that lists the running containers Compose labelled with a
/// project, whichever it is.
fn listing_path() -> String {
    let filters = format!(r#"{{"label":["{PROJECT_LABEL}"]}}"#);
    format!("/containers/json?filters={}", percent_encoded(&filters))
}

/// `text` as a URL's query value.
fn percent_encoded(text: &str) -> String {
    let unreserved = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte);
    (text.bytes())
        .map(|byte| match unreserved(byte) {
            true => char::from(byte).to_string(),
            false => format!("%{byte:02X}"),
        })
        .collect()
}

/// The IDs of the containers of `listed` that Compose labelled `project`.
fn project_containers(listed: &[Listed], project: &str) -> Vec<String> {
    let ours = |container: &&Listed| {
        (container.labels.as_ref())
            .and_then(|labels| labels.get(PROJECT_LABEL))
            .is_some_and(|label| label == project)
    };
    (listed.iter().filter(ours))
        .map(|container| container.id.clone())
        .collect()
}

#[cfg(test)]
mod tests;
