//! The containers seed builds run their steps in: the ID of the image they
//! run, what a step's container holds, and its removal, which a step cut
//! short needs, since killing the runtime's CLI leaves its container running.
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Deserialize;
use shoal_core::process::usage::TreeUsage;
use shoal_daemon_base::containers::JobRuntime;
use tokio::process::Command;

use super::{engine::Engine, jobs::bounded, stats};
use crate::Leases;

/// How long pulling a seed's image may take: an image with a toolchain is
/// large, but a registry that stops answering must not hold the seed up.
const PULL_LIMIT: Duration = Duration::from_secs(30 * 60);

impl Leases {
    /// The ID of `image` as `runtime` has it, which names its content
    /// whatever tag names it, or none while the runtime lacks it.
    pub async fn image_id(&self, runtime: &JobRuntime, image: &str) -> Result<Option<String>> {
        bounded(async {
            let engine = Engine::at(&runtime.docker_host).await?;
            local_image_id(&engine, image).await
        })
        .await
    }

    /// Pull `image` through `runtime`'s CLI, which signs in to its
    /// registry with the user's own credentials.
    pub async fn pull_image(&self, runtime: &JobRuntime, image: &str) -> Result<()> {
        let argv = runtime.cli_argv();
        let (program, args) = argv.split_first().context("the runtime names no CLI")?;
        let mut command = Command::new(program);
        shoal_core::env::hand_down(command.as_std_mut());
        command.args(args).args(["pull", "--quiet", image]);
        crate::subprocess::Run::new(command)
            .timeout(PULL_LIMIT)
            .output()
            .await
            .with_context(|| format!("pull {image}"))?;
        Ok(())
    }

    /// What the container `name` on the API at `docker_host` holds and has
    /// used, or nothing while it does not run.
    pub async fn container_tree_usage(
        &self,
        docker_host: &str,
        name: &str,
    ) -> Result<Option<TreeUsage>> {
        bounded(async {
            let engine = Engine::at(docker_host).await?;
            stats::tree_usage(&engine, name).await
        })
        .await
    }

    /// Whether the kernel's OOM killer killed a process of the container
    /// `name` on the API at `docker_host`, as its state says; none for a
    /// container that has gone.
    pub async fn container_oom_killed(&self, docker_host: &str, name: &str) -> Result<bool> {
        #[derive(Deserialize)]
        struct Inspected {
            #[serde(rename = "State")]
            state: State,
        }
        #[derive(Deserialize)]
        struct State {
            #[serde(rename = "OOMKilled", default)]
            oom_killed: bool,
        }
        let path = format!(
            "/containers/{}/json",
            shoal_core::percent::encoded(name.as_bytes())
        );
        bounded(async {
            let engine = Engine::at(docker_host).await?;
            let inspected = engine.get::<Inspected>(&path).await?;
            Ok(inspected.is_some_and(|inspected| inspected.state.oom_killed))
        })
        .await
    }

    /// Remove the container `name` on the API at `docker_host`, running or
    /// not, with its anonymous volumes; one that has gone counts as removed.
    pub async fn remove_container(&self, docker_host: &str, name: &str) -> Result<()> {
        let path = format!(
            "/containers/{}?force=true&v=true",
            shoal_core::percent::encoded(name.as_bytes())
        );
        bounded(async {
            let engine = Engine::at(docker_host).await?;
            engine.delete(&path).await
        })
        .await
    }
}

/// The ID of `image` among the images `engine` has, if it has it.
async fn local_image_id(engine: &Engine, image: &str) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct Inspected {
        #[serde(rename = "Id")]
        id: String,
    }
    // An image reference's characters need no encoding in a path, and the
    // API takes its slashes as they are, as the runtimes' CLIs send them.
    let path = format!("/images/{image}/json");
    Ok(engine.get::<Inspected>(&path).await?.map(|image| image.id))
}
