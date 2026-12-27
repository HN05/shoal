pub use shoal_daemon_base::allocation::Allocation;

use crate::{Leases, daemon::Daemon};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::space_names::SpaceName;

impl Leases {
    pub async fn notify_allocation<T>(
        &self,
        daemon: &dyn Daemon,
        space: (&SpaceName, &SpaceId),
        outcome: &Allocation<T>,
        busy_prefix: &str,
    ) {
        match outcome {
            Allocation::Granted(_) => {}
            Allocation::Busy(message) => {
                let message = format!("{busy_prefix}{message}");
                (self.notify_unmet(daemon, space, AlertKind::ResourceBusy, message)).await;
            }
            Allocation::Approval(request) => daemon.approvals().announce(request).await,
        }
    }

    /// Tell of a request of `space` that found its lease taken, except one of
    /// the machine's own work, whose process alone hears it.
    pub(crate) async fn notify_unmet(
        &self,
        daemon: &dyn Daemon,
        space: (&SpaceName, &SpaceId),
        kind: AlertKind,
        message: String,
    ) {
        if !shoal_store::tree::is_machine_work(&self.store.state(), space.1) {
            self.notify(daemon, space, kind, message).await;
        }
    }
}
