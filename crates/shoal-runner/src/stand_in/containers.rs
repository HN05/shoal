//! A machine without a container runtime.
use futures_util::future::BoxFuture;

use crate::daemon::JobContainers;

/// No runtime serves its API on this machine.
pub(super) struct NoRuntime;

impl JobContainers for NoRuntime {
    fn container_host(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(async { None })
    }
}
