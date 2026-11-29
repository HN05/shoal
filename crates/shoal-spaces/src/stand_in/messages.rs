//! The messages Shoal queues for agents, in the fixture's store.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_daemon_base::alerts::{About, AlertKind};
use shoal_ids::space_ids::SpaceId;

use crate::alerts::NewAlert;
use crate::daemon::Messages;
use crate::stand_in::Recorded;

impl Messages for Recorded {
    fn queue_agent_message_next_turn<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Messages::queue_agent_message_next_turn(&Absent, id, kind, message)
    }

    fn queue_alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<i64>> {
        Messages::queue_alert(&Absent, id, alert, for_user)
    }

    fn queue_agent_message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        let (id, alert) = (id.clone(), NewAlert::shoal(kind, About::default(), message));
        Box::pin(self.store.write(move |tx| {
            shoal_daemon_base::alerts::insert(tx, Some(&id), &alert, true, false)?;
            Ok(())
        }))
    }
}
