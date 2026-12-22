use std::sync::{Arc, Mutex};

use anyhow::Result;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::hub::{notices::Fallback, routing::Told};
use shoal_store::Write;

use crate::{daemon::NoticeRecords, follow_ups::FollowUps};

/// The events a machine records for its hub, which holds none while it
/// joined no network.
#[derive(Clone, Default)]
pub(crate) struct Outbox {
    pub(crate) alone: bool,
    pub(crate) events: Arc<Mutex<Vec<(Told, Fallback)>>>,
}

impl Outbox {
    pub(crate) fn events(&self) -> Vec<(Told, Fallback)> {
        self.events.lock().unwrap().clone()
    }
}

impl NoticeRecords for Outbox {
    fn record_event(
        &self,
        _: &Write<'_>,
        told: Told,
        fallback: Fallback,
    ) -> Result<Option<FollowUps>> {
        if self.alone {
            return Ok(None);
        }
        self.events.lock().unwrap().push((told, fallback));
        Ok(Some(FollowUps::wake(Wake::HubOutbox)))
    }
}
