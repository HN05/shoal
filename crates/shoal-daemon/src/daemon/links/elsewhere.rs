//! The hub, as links read its directory of the other machines' spaces and
//! pass the item activity of this machine's spaces up through it to their
//! coordinators on other machines.
use crate::daemon::scope::Caller;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::{delivery_ids::DeliveryId, space_ids::SpaceId};
use shoal_links::daemon::{Hub, Relay};
use shoal_protocol::{hub::directory::Directory, model::SpaceRef};

use crate::daemon::{Manager, alerts::AlertKind, hub_service::Event};

impl Hub for Manager {
    fn reaches_hub(&self) -> bool {
        self.hub.reaches_hub(self)
    }

    fn coordinator_elsewhere<'a>(&'a self, below: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(self.hub.coordinator_elsewhere(self, below))
    }

    fn other_machines(&self) -> BoxFuture<'_, Result<Option<Directory>>> {
        Box::pin(async move {
            let view = self
                .hub
                .hub_view(self, Caller::root(), Question::Control)
                .await?;
            Ok(view.map(|view| view.directory))
        })
    }

    fn in_network(&self) -> BoxFuture<'_, bool> {
        Box::pin(async move { !matches!(self.hub.this_machine(self).await, Ok(None)) })
    }
}

impl Relay for Manager {
    fn pass_up_activity<'a>(
        &'a self,
        above: SpaceId,
        space: &'a SpaceRef,
        message: String,
        delivery: DeliveryId,
    ) -> BoxFuture<'a, Result<()>> {
        let event = Event {
            name: &space.name,
            space: &space.id,
            kind: AlertKind::ItemActivity,
            for_user: false,
            message,
            files: &[],
            wakes: AlertKind::ItemActivity.wakes(),
            delivery,
        };
        Box::pin(self.hub.pass_up_now(self, above, event))
    }
}
