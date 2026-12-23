use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::directory::Directory;

use super::StandIn;
use crate::daemon::Hub;

impl Hub for StandIn {
    fn reaches_hub(&self) -> bool {
        Absent.reaches_hub()
    }

    fn coordinator_elsewhere<'a>(&'a self, below: &'a SpaceId) -> BoxFuture<'a, bool> {
        Absent.coordinator_elsewhere(below)
    }

    fn other_machines(&self) -> BoxFuture<'_, Result<Option<Directory>>> {
        let directory = match &self.hub {
            None => Ok(None),
            Some(Ok(directory)) => Ok(Some(directory.clone())),
            Some(Err(error)) => Err(anyhow::anyhow!("{error}")),
        };
        Box::pin(async { directory })
    }

    fn in_network(&self) -> BoxFuture<'_, bool> {
        Absent.in_network()
    }
}
