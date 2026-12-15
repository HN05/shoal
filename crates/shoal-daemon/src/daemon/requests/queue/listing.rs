use shoal_protocol::hub::Location;

use super::{Answer, Body, Caller, Manager};

pub(super) async fn read(manager: &Manager, caller: &Caller, location: Option<Location>) -> Answer {
    let include_local_disk = !matches!(location, Some(Location::Other(_)));
    let queues = match location {
        Some(location) => {
            manager
                .coordination
                .machine_queue(manager, caller, location)
                .await
        }
        None => {
            manager
                .coordination
                .queues_everywhere(manager, caller)
                .await
        }
    };
    let parts = queues.map(|mut queues| {
        if include_local_disk {
            queues.disk = manager.disk_status.borrow().clone();
        }
        queues.into_parts()
    });
    Answer::pages(parts, Body::QueuesEverywhere)
}
