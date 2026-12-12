//! What the containers of a job that runs in its workspace's containers get
//! of the workspace: its directories at their host paths, and the variables
//! its steps would get on the host, with the shared `CARGO_HOME` that work
//! in a workspace's containers uses.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use shoal_core::{fsutil::copy::clone_or_copy_keeping_times, presets};
use shoal_forge::ci::runner::{JobMount, RunnerRequests};
use shoal_forge_types::ForgeRepo;
use shoal_protocol::{
    env,
    model::{QueuedJob, Workspace},
};

use super::claims::{job_env, preset_job_environment};
use crate::{Runner, daemon::Daemon, log};

/// What the presets of a workspace give work in its containers.
struct ContainerPresets {
    env: BTreeMap<String, String>,
    /// The shared `CARGO_HOME` cache, which a fork's job must never write
    /// whatever its variables say, if the presets keep one.
    cargo_home: Option<PathBuf>,
}

impl Runner {
    /// What a job's containers get of its `workspace`: the directories of
    /// the host it uses, and the variables a host job's steps get, which
    /// reach no container through the runner's own environment, `jobserver`
    /// among them, with those its presets give work in containers. The
    /// `PATH` prefix goes, since it prefixes the host's `PATH`. A `fork`'s
    /// job mounts its own copy of the shared `CARGO_HOME` cache at the
    /// cache's path, whatever `[env]` sets, so it never writes the sources
    /// the repository's own jobs read.
    pub(super) async fn workspace_reach(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        (fork, jobserver): (bool, Option<&Path>),
    ) -> Result<(Vec<JobMount>, Vec<(String, String)>)> {
        let directories = daemon
            .workspaces()
            .workspace_directories(&workspace.id)
            .await?;
        let mut env = daemon
            .workspaces()
            .workspace_environment(&workspace.id)
            .await?;
        let container = container_presets(daemon, workspace).await?;
        env.remove(env::PATH_PREFIX);
        env.extend(job_env(workspace, jobserver));
        env.extend(preset_job_environment(daemon, workspace).await?);
        env.extend(container.env);
        let private = match container.cargo_home.filter(|_| fork) {
            Some(shared) => Some(private_copy(daemon, workspace, &shared).await?),
            None => None,
        };
        let mounts = job_mounts(directories, private.as_ref());
        Ok((mounts, env.into_iter().collect()))
    }
}

impl Runner {
    /// Whether `job`'s run runs a fork's code, as the forge says now, since
    /// a job's stored run keeps no answer. A read that fails counts as a
    /// fork, whose job then only takes a copy it may not need.
    pub(super) async fn runs_fork(&self, forge: &ForgeRepo, job: &QueuedJob) -> bool {
        match forge
            .job_run(&self.forges.user_account(), job.job.run)
            .await
        {
            Ok(run) => run.fork,
            Err(error) => {
                log!(
                    "runner: whether {} runs a fork's code: {error:#}",
                    job.job.name
                );
                true
            }
        }
    }
}

/// What the presets of the job workspace `workspace` give work in its
/// containers where `[env]` does not set it, rendered with its repository's
/// caches.
async fn container_presets(daemon: &dyn Daemon, workspace: &Workspace) -> Result<ContainerPresets> {
    let settings = daemon.settings().workspace_settings(workspace).await?;
    let repository = (daemon.repositories())
        .repository(workspace.repository_id())
        .await?;
    let names = settings.setup.presets.as_deref().unwrap_or_default();
    let values = presets::container_environment(names, &settings.env);
    let caches = shoal_core::caches::locate(&repository, &settings.caches);
    let cargo_home = caches.get(presets::CARGO_HOME_CACHE).cloned();
    let rendered = shoal_core::env::render_cache_placeholders(&values, &caches);
    let env = (rendered.into_iter())
        .map(|(name, value)| {
            let value = value.into_string().ok();
            Ok((
                name.clone(),
                value.with_context(|| format!("{name} is not UTF-8"))?,
            ))
        })
        .collect::<Result<_>>()?;
    Ok(ContainerPresets { env, cargo_home })
}

/// A copy of the `shared` directory for the job of `workspace` alone, in its
/// temporary directory, which goes with the workspace.
async fn private_copy(
    daemon: &dyn Daemon,
    workspace: &Workspace,
    shared: &Path,
) -> Result<(PathBuf, PathBuf)> {
    let repository = (daemon.repositories())
        .repository(workspace.repository_id())
        .await?;
    let tmp_dir = shoal_core::tmp_dirs::directory(&repository, &workspace.id)?;
    let name = shared
        .file_name()
        .context("the shared directory has no name")?;
    let copy = tmp_dir.join(name);
    // An earlier claim of the job may have left one.
    match std::fs::remove_dir_all(&copy) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            return Err(error).with_context(|| format!("remove {}", copy.display()));
        }
        _ => {}
    }
    if shared.exists() {
        (clone_or_copy_keeping_times(shared, &copy).await)
            .with_context(|| format!("copy {}", shared.display()))?;
    } else {
        std::fs::create_dir_all(&copy).with_context(|| format!("create {}", copy.display()))?;
    }
    Ok((copy, shared.to_owned()))
}

/// The mounts of `directories`, each at its host path, but for `private`, a
/// copy and the directory it stands in for, which mounts the copy there.
fn job_mounts(directories: Vec<PathBuf>, private: Option<&(PathBuf, PathBuf)>) -> Vec<JobMount> {
    (directories.into_iter())
        .map(|path| match private {
            Some((copy, shared)) if *shared == path => JobMount {
                source: copy.clone(),
                target: path,
            },
            _ => JobMount::at_host_path(path),
        })
        .collect()
}

#[cfg(test)]
mod tests;
