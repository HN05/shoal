//! A machine without a container runtime, and one whose runtime records
//! the runner's sweeps.
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

use crate::daemon::JobContainers;

/// No runtime serves its API on this machine.
pub(super) struct NoRuntime;

impl JobContainers for NoRuntime {
    fn container_host(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(async { None })
    }

    fn remove_job_containers<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn sweep_job_containers<'a>(&'a self, _: &'a HashSet<SpaceId>) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// A runtime that records the live spaces of each sweep.
#[derive(Clone, Default)]
pub(crate) struct Runtime {
    pub(crate) sweeps: Arc<Mutex<Vec<HashSet<SpaceId>>>>,
}

impl JobContainers for Runtime {
    fn container_host(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(async { Some("unix:///run/docker.sock".to_owned()) })
    }

    fn remove_job_containers<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn sweep_job_containers<'a>(&'a self, live: &'a HashSet<SpaceId>) -> BoxFuture<'a, Result<()>> {
        self.sweeps.lock().unwrap().push(live.clone());
        Box::pin(async { Ok(()) })
    }
}
