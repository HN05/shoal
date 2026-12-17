//! A machine without a container runtime, and one whose runtime records
//! the containers removed from it.
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_core::process::usage::TreeUsage;
use shoal_daemon_base::containers::{JobRuntime, RuntimeAnswer};

use crate::daemon::Containers;

/// No runtime serves its API on this machine.
pub(crate) struct NoRuntime;

impl Containers for NoRuntime {
    fn job_runtime(&self) -> BoxFuture<'_, RuntimeAnswer> {
        Box::pin(async { RuntimeAnswer::Absent })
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

/// A runtime whose socket exists but whose API does not answer.
pub(crate) struct Unanswering;

impl Containers for Unanswering {
    fn job_runtime(&self) -> BoxFuture<'_, RuntimeAnswer> {
        Box::pin(async { RuntimeAnswer::Unanswered })
    }

    fn image_id<'a>(
        &'a self,
        runtime: &'a JobRuntime,
        image: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        NoRuntime.image_id(runtime, image)
    }

    fn pull_image<'a>(
        &'a self,
        runtime: &'a JobRuntime,
        image: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        NoRuntime.pull_image(runtime, image)
    }

    fn container_usage<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<Option<TreeUsage>>> {
        NoRuntime.container_usage(docker_host, name)
    }

    fn container_oom_killed<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<bool>> {
        NoRuntime.container_oom_killed(docker_host, name)
    }

    fn remove_container<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        NoRuntime.remove_container(docker_host, name)
    }
}

/// The ID of every image [`Removing`] has.
pub(crate) const IMAGE_ID: &str = "sha256:1";

/// A runtime that has every image, as [`IMAGE_ID`], and removes every
/// container a test asks it to, recording each name.
#[derive(Clone, Default)]
pub(crate) struct Removing {
    pub(crate) removed: Arc<Mutex<Vec<String>>>,
}

impl Containers for Removing {
    fn job_runtime(&self) -> BoxFuture<'_, RuntimeAnswer> {
        let runtime = JobRuntime {
            runtime: shoal_protocol::containers::ContainerRuntime::Podman,
            docker_host: "unix:///run/podman.sock".into(),
            mode: shoal_daemon_base::containers::RuntimeMode::Rootless,
        };
        Box::pin(async move { RuntimeAnswer::Serves(runtime) })
    }

    fn image_id<'a>(
        &'a self,
        _: &'a JobRuntime,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(async { Ok(Some(IMAGE_ID.to_owned())) })
    }

    fn pull_image<'a>(&'a self, _: &'a JobRuntime, _: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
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
