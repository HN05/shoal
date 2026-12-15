//! A machine without a container runtime, and one whose runtime records
//! the containers removed from it.
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_core::process::usage::TreeUsage;
use shoal_daemon_base::containers::JobRuntime;

use crate::daemon::Containers;

/// No runtime serves its API on this machine.
pub(crate) struct NoRuntime;

impl Containers for NoRuntime {
    fn job_runtime(&self) -> BoxFuture<'_, Option<JobRuntime>> {
        Box::pin(async { None })
    }

    fn image_id<'a>(
        &'a self,
        _: &'a JobRuntime,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(async { bail!("no container runtime serves its API here") })
    }

    fn pull_image<'a>(&'a self, _: &'a JobRuntime, _: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { bail!("no container runtime serves its API here") })
    }

    fn container_usage<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<TreeUsage>>> {
        Box::pin(async { bail!("no container runtime serves its API here") })
    }

    fn container_oom_killed<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { bail!("no container runtime serves its API here") })
    }

    fn remove_container<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { bail!("no container runtime serves its API here") })
    }
}

/// A runtime that removes every container a test asks it to, and records
/// each name.
#[derive(Clone, Default)]
pub(crate) struct Removing {
    pub(crate) removed: Arc<Mutex<Vec<String>>>,
}

impl Containers for Removing {
    fn job_runtime(&self) -> BoxFuture<'_, Option<JobRuntime>> {
        let runtime = JobRuntime {
            runtime: shoal_protocol::containers::ContainerRuntime::Podman,
            docker_host: "unix:///run/podman.sock".into(),
            mode: shoal_daemon_base::containers::RuntimeMode::Rootless,
        };
        Box::pin(async move { Some(runtime) })
    }

    fn image_id<'a>(
        &'a self,
        _: &'a JobRuntime,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(async { bail!("the runtime keeps no images") })
    }

    fn pull_image<'a>(&'a self, _: &'a JobRuntime, _: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { bail!("the runtime pulls no images") })
    }

    fn container_usage<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<TreeUsage>>> {
        Box::pin(async { Ok(None) })
    }

    fn container_oom_killed<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    fn remove_container<'a>(&'a self, _: &'a str, name: &'a str) -> BoxFuture<'a, Result<()>> {
        self.removed.lock().unwrap().push(name.to_owned());
        Box::pin(async { Ok(()) })
    }
}
