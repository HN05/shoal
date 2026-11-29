//! The registered repositories as coordination reads them.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_protocol::model::Repository;

use crate::daemon::Repositories;
use crate::repository::Selector;
use crate::stand_in::Recorded;

/// The repositories a test registers.
impl shoal_coordination::daemon::Repositories for Recorded {
    fn repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>> {
        Repositories::repository(self, selector)
    }

    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        shoal_coordination::daemon::Repositories::repositories(&Absent)
    }
}
