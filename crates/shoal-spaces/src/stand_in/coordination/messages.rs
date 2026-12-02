//! What reaches space 0, the user, in the fixture's store; no space's
//! agent takes alerts here.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{alerts::MarkedAlert, space_names::SpaceSelector};

use crate::alerts::NewAlert;
use crate::stand_in::Recorded;

impl shoal_coordination::daemon::Messages for Recorded {
    fn queue_alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<i64>> {
        shoal_coordination::daemon::Messages::queue_alert(&Absent, id, alert, for_user)
    }

    fn alert_party<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<Option<i64>>> {
        if !id.is_root() {
            return Absent.alert_party(id, alert, for_user);
        }
        Box::pin(self.store.write(move |tx| match for_user {
            true => Ok(Some(
                shoal_daemon_base::notifications::insert(tx, &alert)?.id,
            )),
            false => Ok(None),
        }))
    }

    fn mark_messages_delivered<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        alerts: Vec<MarkedAlert>,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.mark_messages_delivered(selector, alerts)
    }
}
