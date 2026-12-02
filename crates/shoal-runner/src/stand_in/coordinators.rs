//! No space above another with an agent, so space 0, the user, coordinates
//! every space.
use std::sync::Arc;

use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::{NewAlert, Sent};
use shoal_daemon_base::notifications::{Coordinators, Notifications, Source};

/// No space above any other has an agent: what goes up reaches the
/// user's `notifications`.
pub(super) struct Uncoordinated(pub(super) Arc<Notifications>);

impl Coordinators for Uncoordinated {
    fn tell<'a>(
        &'a self,
        alert: NewAlert,
        for_user: bool,
        _: Source,
    ) -> BoxFuture<'a, anyhow::Result<Sent>> {
        Box::pin(async move {
            if !for_user {
                return Ok(Sent::default());
            }
            let id = self.0.record_for_user(alert).await?;
            Ok(Sent {
                alerts: vec![id],
                user: true,
                ..Sent::default()
            })
        })
    }
}
