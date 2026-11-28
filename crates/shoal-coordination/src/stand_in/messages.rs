//! The alerts queued for agents, in the fixture's store.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::Recorded;
use crate::{alerts::NewAlert, daemon::Messages};

impl Messages for Recorded {
    fn queue_alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        _: bool,
    ) -> BoxFuture<'a, Result<i64>> {
        let id = id.clone();
        Box::pin(
            self.0.store.write(move |tx| {
                shoal_daemon_base::alerts::insert(tx, Some(&id), &alert, true, false)
            }),
        )
    }

    fn mark_messages_delivered<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        alerts: Vec<shoal_protocol::alerts::MarkedAlert>,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.mark_messages_delivered(selector, alerts)
    }
}
