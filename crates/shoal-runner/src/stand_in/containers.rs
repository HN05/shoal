//! A machine without a container runtime, and one whose runtime lists
//! containers of given jobs and records what the runner removes.
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::containers::JobContainerRemoval;
use shoal_ids::space_ids::SpaceId;

use crate::daemon::JobContainers;

/// No runtime serves its API on this machine.
pub(super) struct NoRuntime;

impl JobContainers for NoRuntime {
    fn container_host(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(async { None })
    }

    fn job_container_removal<'a>(
        &'a self,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<JobContainerRemoval>> {
        Box::pin(async { Ok(JobContainerRemoval::default()) })
    }

    fn job_container_spaces(&self) -> BoxFuture<'_, Result<Vec<SpaceId>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn remove_job_containers<'a>(
        &'a self,
        _: &'a JobContainerRemoval,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// A runtime that runs a container named after each of `spaces`, with a
/// volume of the same name, and records each removal. It refuses them
/// while `refusing`.
#[derive(Clone, Default)]
pub(crate) struct Runtime {
    pub(crate) spaces: Arc<Mutex<Vec<SpaceId>>>,
    pub(crate) removed: Arc<Mutex<Vec<JobContainerRemoval>>>,
    pub(crate) refusing: Arc<Mutex<bool>>,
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
    fn container_host(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(async { Some("unix:///run/docker.sock".to_owned()) })
    }

    fn job_container_removal<'a>(
        &'a self,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<JobContainerRemoval>> {
        let runs = self.spaces.lock().unwrap().contains(space);
        Box::pin(async move {
            Ok(if runs {
                Self::removal(space)
            } else {
                Default::default()
            })
        })
    }

    fn job_container_spaces(&self) -> BoxFuture<'_, Result<Vec<SpaceId>>> {
        let spaces = self.spaces.lock().unwrap().clone();
        Box::pin(async move { Ok(spaces) })
    }

    fn remove_job_containers<'a>(
        &'a self,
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
