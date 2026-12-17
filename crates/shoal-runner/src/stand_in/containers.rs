//! A machine without a container runtime, and one whose Docker lists
//! containers of given jobs and records what the runner removes.
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::containers::{JobContainerRemoval, JobRuntime, RuntimeAnswer, RuntimeMode};
use shoal_ids::space_ids::SpaceId;

use crate::daemon::JobContainers;

/// No runtime serves its API on this machine.
pub(super) struct NoRuntime;

impl JobContainers for NoRuntime {
    fn job_runtime(&self) -> BoxFuture<'_, Option<JobRuntime>> {
        Box::pin(async { None })
    }

    fn job_runtime_answer(&self) -> BoxFuture<'_, RuntimeAnswer> {
        Box::pin(async { RuntimeAnswer::Absent })
    }

    fn job_container_removal<'a>(
        &'a self,
        docker_host: &'a str,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<JobContainerRemoval>> {
        Box::pin(async move { bail!("the container API at {docker_host} does not answer") })
    }

    fn job_image<'a>(
        &'a self,
        _: &'a str,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(async { Ok(None) })
    }

    fn job_container_spaces(&self) -> BoxFuture<'_, Vec<(String, SpaceId)>> {
        Box::pin(async { Vec::new() })
    }

    fn remove_job_containers<'a>(
        &'a self,
        docker_host: &'a str,
        _: &'a JobContainerRemoval,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { bail!("the container API at {docker_host} does not answer") })
    }
}

/// The API of the stand-in Docker.
pub(crate) const DOCKER_HOST: &str = "unix:///run/docker.sock";

/// A Docker that runs a container named after each of `spaces`, with a
/// volume of the same name, and records each removal. It refuses them
/// while `refusing`. It runs rootless unless `mode` says otherwise.
#[derive(Clone)]
pub(crate) struct Runtime {
    pub(crate) spaces: Arc<Mutex<Vec<SpaceId>>>,
    pub(crate) removed: Arc<Mutex<Vec<JobContainerRemoval>>>,
    pub(crate) refusing: Arc<Mutex<bool>>,
    pub(crate) mode: Arc<Mutex<RuntimeMode>>,
    /// The image each job's container runs.
    pub(crate) images: Arc<Mutex<std::collections::HashMap<SpaceId, String>>>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            spaces: Arc::default(),
            removed: Arc::default(),
            refusing: Arc::default(),
            mode: Arc::new(Mutex::new(RuntimeMode::Rootless)),
            images: Arc::default(),
        }
    }
}

impl Runtime {
    /// The removal of the container of `space`.
    pub(crate) fn removal(space: &SpaceId) -> JobContainerRemoval {
        JobContainerRemoval {
            containers: vec![space.to_string()],
            volumes: vec![space.to_string()],
            networks: Vec::new(),
        }
    }
}

impl JobContainers for Runtime {
    fn job_runtime(&self) -> BoxFuture<'_, Option<JobRuntime>> {
        let runtime = JobRuntime {
            runtime: shoal_protocol::containers::ContainerRuntime::Docker,
            docker_host: DOCKER_HOST.to_owned(),
            mode: *self.mode.lock().unwrap(),
        };
        Box::pin(async move { Some(runtime) })
    }

    fn job_runtime_answer(&self) -> BoxFuture<'_, RuntimeAnswer> {
        Box::pin(async move {
            match self.job_runtime().await {
                Some(runtime) => RuntimeAnswer::Serves(runtime),
                None => RuntimeAnswer::Absent,
            }
        })
    }

    fn job_container_removal<'a>(
        &'a self,
        _: &'a str,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<JobContainerRemoval>> {
        let runs = self.spaces.lock().unwrap().contains(space);
        Box::pin(async move {
            Ok(if runs {
                Self::removal(space)
            } else {
                JobContainerRemoval::default()
            })
        })
    }

    fn job_image<'a>(
        &'a self,
        _: &'a str,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        let image = self.images.lock().unwrap().get(space).cloned();
        Box::pin(async move { Ok(image) })
    }

    fn job_container_spaces(&self) -> BoxFuture<'_, Vec<(String, SpaceId)>> {
        let spaces = self.spaces.lock().unwrap().clone();
        let listed = (spaces.into_iter())
            .map(|space| (DOCKER_HOST.to_owned(), space))
            .collect();
        Box::pin(async move { listed })
    }

    fn remove_job_containers<'a>(
        &'a self,
        _: &'a str,
        removal: &'a JobContainerRemoval,
    ) -> BoxFuture<'a, Result<()>> {
        let refused = *self.refusing.lock().unwrap();
        if !refused {
            self.removed.lock().unwrap().push(removal.clone());
            let mut spaces = self.spaces.lock().unwrap();
            spaces.retain(|space| !removal.containers.contains(&space.to_string()));
        }
        Box::pin(async move {
            if refused {
                bail!("the volume is in use");
            }
            Ok(())
        })
    }
}
