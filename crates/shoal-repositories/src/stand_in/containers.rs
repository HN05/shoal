//! A machine without a container runtime.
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
