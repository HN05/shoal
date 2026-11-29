//! Coordination's routes, as links ask whom a space's events reach.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_coordination::alerts::Recipients;
use shoal_daemon_base::notifications::Source;
use shoal_ids::space_ids::SpaceId;
use shoal_links::daemon::Routing;
use shoal_store::tree::Receiver;

use crate::daemon::manager::Manager;

impl Routing for Manager {
    fn coordinator_route<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Receiver>>> {
        Box::pin(async move {
            Ok(
                match self.coordination.route_up(self, id, Source::Daemon).await? {
                    Recipients::Coordinator(coordinator) => Some(Receiver::Here(coordinator)),
                    Recipients::Above(above) => Some(Receiver::Elsewhere(above)),
                    Recipients::User | Recipients::Spaces(_) => None,
                },
            )
        })
    }
}
