//! What each workspace's running containers use, as the runtime's Engine
//! API reads them: one listing of the containers Compose labelled, then a
//! stats sample of each.
use std::collections::HashMap;

use anyhow::{Result, anyhow};
use futures_util::future;
use serde::Deserialize;
use shoal_core::process::usage::TreeUsage;
use shoal_daemon_base::containers::ContainerUsage;
use shoal_ids::space_ids::SpaceId;

use super::{PROJECT_LABEL, sample, swap};
use crate::containers::engine::Engine;
use shoal_protocol::containers::ContainerProject;

/// What the running containers of each of `projects` use, as `engine` reads
/// them.
pub(super) async fn read(
    engine: &Engine,
    projects: &[ContainerProject],
) -> Vec<(SpaceId, Result<ContainerUsage>)> {
    let listed: Vec<Listed> = match engine.get(&listing_path()).await {
        Ok(listed) => listed.unwrap_or_default(),
        Err(error) => {
            return (projects.iter())
                .map(|project| (project.workspace_id.clone(), Err(anyhow!("{error:#}"))))
                .collect();
        }
    };
    let groups = (projects.iter())
        .map(|project| {
            let containers = project_containers(&listed, &project.project);
            (project.workspace_id.clone(), containers)
        })
        .collect();
    grouped_usage(engine, groups).await
}

/// What the containers of each group use together, as `engine` reads them,
/// each group with the space it counts for.
pub(super) async fn grouped_usage(
    engine: &Engine,
    groups: Vec<(SpaceId, Vec<String>)>,
) -> Vec<(SpaceId, Result<ContainerUsage>)> {
    let all = groups.iter().flat_map(|(_, ids)| ids.iter().cloned());
    let samples = sample_each(engine, all.collect()).await;
    (groups.into_iter())
        .map(|(space, ids)| (space, project_usage(&ids, &samples)))
        .collect()
}

/// What each of `containers` uses, by its ID. Each sample waits for a
/// second reading, a second apart on Docker, so they all run at once, as
/// `docker stats` reads them, and the sample takes that second whatever
/// their number.
async fn sample_each(
    engine: &Engine,
    containers: Vec<String>,
) -> HashMap<String, Result<ContainerUsage>> {
    let samples = containers.into_iter().map(|id| async move {
        let usage = container_usage(engine, &id).await;
        (id, usage)
    });
    future::join_all(samples).await.into_iter().collect()
}

/// What a project's `containers` use together, as `samples` read them, or
/// why one could not be read.
fn project_usage(
    containers: &[String],
    samples: &HashMap<String, Result<ContainerUsage>>,
) -> Result<ContainerUsage> {
    (containers.iter()).try_fold(ContainerUsage::default(), |total, id| {
        let usage = (samples[id].as_ref()).map_err(|error| anyhow!("{error:#}"))?;
        Ok(total.plus(usage))
    })
}

/// What container `id` uses, its swap included, or nothing once it has
/// gone. Its cgroup's swap counts where the sample does not say.
async fn container_usage(engine: &Engine, id: &str) -> Result<ContainerUsage> {
    let path = format!("/containers/{id}/stats?stream=false");
    let Some(sample) = engine.get::<sample::Sample>(&path).await? else {
        return Ok(ContainerUsage::default());
    };
    Ok(with_cgroup_swap(engine, id, &sample).await)
}

/// What container `id` holds, its swap included, and the CPU time it used,
/// as a process tree's reading counts them, from one reading; nothing once
/// it has gone.
pub(in crate::containers) async fn tree_usage(
    engine: &Engine,
    id: &str,
) -> Result<Option<TreeUsage>> {
    let id = shoal_core::percent::encoded(id.as_bytes());
    let path = format!("/containers/{id}/stats?stream=false&one-shot=true");
    let Some(sample) = engine.get::<sample::Sample>(&path).await? else {
        return Ok(None);
    };
    let usage = with_cgroup_swap(engine, &id, &sample).await;
    Ok(Some(TreeUsage {
        memory: usage.memory_bytes,
        cpu: sample.cpu_time(),
        programs: Default::default(),
    }))
}

/// What `sample` says container `id` uses, with what its cgroup swapped
/// out where the sample does not say.
async fn with_cgroup_swap(engine: &Engine, id: &str, sample: &sample::Sample) -> ContainerUsage {
    let mut usage = sample::usage(sample);
    if !sample.reports_swap() {
        let swapped = swap::cgroup_swap(engine, id).await.unwrap_or(0);
        usage.memory_bytes = usage.memory_bytes.saturating_add(swapped);
        usage.outlasting_bytes = usage.outlasting_bytes.saturating_add(swapped);
    }
    usage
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
    format!(
        "/containers/json?filters={}",
        shoal_core::percent::encoded(filters.as_bytes())
    )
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
