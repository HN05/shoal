use anyhow::{Context, Result, anyhow, bail};
use futures_util::{StreamExt, stream};
use serde::Deserialize;
use shoal_daemon_base::containers::ContainerUsage;
use shoal_ids::space_ids::SpaceId;
use tokio::process::Command;

use super::PROJECT_LABEL;
use crate::containers::compose;
use shoal_protocol::containers::{ContainerProject, ContainerRuntime};

const PROJECTS_LISTED_AT_ONCE: usize = 4;

/// One `stats` reads every project's containers, since it waits a while for
/// each reading whatever their number.
pub(super) async fn read(
    runtime: ContainerRuntime,
    projects: Vec<ContainerProject>,
) -> Vec<(SpaceId, Result<ContainerUsage>)> {
    let program = compose::tool(runtime).program();
    let listed: Vec<(SpaceId, Result<Vec<String>>)> = stream::iter(projects)
        .map(|project| async move {
            let containers = running_containers(program, &project.project).await;
            (project.workspace_id, containers)
        })
        .buffer_unordered(PROJECTS_LISTED_AT_ONCE)
        .collect()
        .await;
    let containers: Vec<&String> = (listed.iter())
        .filter_map(|(_, containers)| containers.as_ref().ok())
        .flatten()
        .collect();
    let readings = read_stats(program, &containers).await;
    (listed.into_iter())
        .map(|(workspace, containers)| {
            let usage = containers.and_then(|containers| match &readings {
                Ok(readings) => project_usage(&containers, readings),
                Err(error) => Err(anyhow!("{error:#}")),
            });
            (workspace, usage)
        })
        .collect()
}

async fn running_containers(program: &str, project: &str) -> Result<Vec<String>> {
    let mut list = Command::new(program);
    shoal_core::env::hand_down(list.as_std_mut());
    let label = format!("label={PROJECT_LABEL}={project}");
    list.args(["ps", "--quiet", "--no-trunc", "--filter", &label]);
    let listed = run(list).await?;
    Ok(listed.split_whitespace().map(str::to_owned).collect())
}

async fn read_stats(program: &str, containers: &[&String]) -> Result<Vec<Reading>> {
    if containers.is_empty() {
        return Ok(Vec::new());
    }
    let mut stats = Command::new(program);
    shoal_core::env::hand_down(stats.as_std_mut());
    stats.args(["stats", "--no-stream", "--format", "json"]);
    stats.args(containers);
    parse_stats(&run(stats).await?).with_context(|| format!("{program} stats"))
}

async fn run(command: Command) -> Result<String> {
    let described = describe(&command);
    crate::subprocess::Run::new(command)
        .output()
        .await
        .context(described)
}

fn describe(command: &Command) -> String {
    let command = command.as_std();
    let first = command.get_args().next().unwrap_or_default();
    format!(
        "{} {}",
        command.get_program().to_string_lossy(),
        first.to_string_lossy()
    )
}

#[derive(Debug, PartialEq)]
struct Reading {
    /// `stats` may shorten the ID.
    id: String,
    /// None for a container without a reading yet.
    usage: Option<ContainerUsage>,
}

/// Fails for a container `stats` did not read, which it would otherwise
/// count as holding nothing.
fn project_usage(containers: &[String], readings: &[Reading]) -> Result<ContainerUsage> {
    (containers.iter()).try_fold(ContainerUsage::default(), |total, id| {
        let read = (readings.iter())
            .find(|reading| !reading.id.is_empty() && id.starts_with(&reading.id))
            .and_then(|reading| reading.usage)
            .with_context(|| format!("container {id} has no reading"))?;
        Ok(total.plus(&read))
    })
}

/// Docker and Podman spell these fields differently.
#[derive(Deserialize)]
struct Stats {
    #[serde(rename = "ID", alias = "id")]
    id: String,
    #[serde(rename = "CPUPerc", alias = "cpu_percent")]
    cpu: String,
    /// Such as `1.5MiB / 7.6GiB`.
    #[serde(rename = "MemUsage", alias = "mem_usage")]
    memory: String,
}

fn parse_stats(output: &str) -> Result<Vec<Reading>> {
    let listed: Vec<Stats> = compose::parse_listing(output)?;
    (listed.into_iter())
        .map(|stats| {
            let used = stats.memory.split('/').next().unwrap_or_default();
            let cpu_percent = percent(&stats.cpu)?;
            Ok(Reading {
                id: stats.id,
                usage: bytes(used)?.map(|memory_bytes| ContainerUsage {
                    cpu_percent,
                    memory_bytes,
                    outlasting_bytes: 0,
                }),
            })
        })
        .collect()
}

/// `12.5%`, or `--` for a container without a reading yet.
fn percent(text: &str) -> Result<f64> {
    let text = text.trim();
    if text == "--" {
        return Ok(0.0);
    }
    let number = text.strip_suffix('%').unwrap_or(text).trim();
    number
        .parse()
        .with_context(|| format!("{text:?} is not a percentage"))
}

/// Docker's binary units or Podman's decimal ones, such as `1.5MiB` or
/// `1.5MB`, or `--` for a container without a reading yet.
fn bytes(text: &str) -> Result<Option<u64>> {
    let text = text.trim();
    if text == "--" {
        return Ok(None);
    }
    let unit_at = text
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(unit_at);
    let number: f64 = (number.trim().parse()).with_context(|| format!("{text:?} is not a size"))?;
    let factor = match unit {
        "" | "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => bail!("{text:?} is not a size"),
    };
    Ok(Some((number * factor) as u64))
}

#[cfg(test)]
mod tests;
