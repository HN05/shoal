//! The alerts, which the fixture records for its tests to read.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::{About, AlertKind};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

use super::Recorded;
use crate::daemon::{AlertRecords, Alerts};
use crate::queue::wake::StillBlocked;

impl Alerts for Recorded {
    fn notify<'a>(
        &'a self,
        _: Option<&'a SpaceName>,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()> {
        self.notified.lock().unwrap().push((kind, message));
        Box::pin(async {})
    }

    fn notify_about(&self, _: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()> {
        self.notified.lock().unwrap().push((kind, message));
        Box::pin(async {})
    }

    fn notify_space<'a>(
        &'a self,
        _: &'a SpaceName,
        _: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()> {
        self.notified.lock().unwrap().push((kind, message));
        Box::pin(async {})
    }

    fn report_state_failure<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        error: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        let mut failures = self.state_failures.lock().unwrap();
        failures.push((selector.clone(), error.to_owned()));
        Box::pin(async { Ok(()) })
    }

    fn tell_still_blocked<'a>(&'a self, _: &'a SpaceId, _: StillBlocked) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

/// Records each alert for the user in the writer's transaction, as the
/// daemon does for one that no coordinator takes.
impl AlertRecords for Recorded {
    fn notify(
        &self,
        tx: &shoal_store::Write<'_>,
        agents: &shoal_store::tree::TrackedAgents,
        alert: shoal_daemon_base::alerts::NewAlert,
    ) -> Result<shoal_daemon_base::notifications::Alerted> {
        let running = (alert.kind, agents.spaces().to_vec());
        self.running_told.lock().unwrap().push(running);
        let recorded = shoal_daemon_base::notifications::insert(tx, &alert)?;
        Ok(shoal_daemon_base::notifications::Alerted {
            user: recorded.new,
            ..Default::default()
        })
    }

    /// A space the stand-in does not record takes nothing.
    fn tell_space(
        &self,
        tx: &shoal_store::Write<'_>,
        id: &SpaceId,
        kind: AlertKind,
        message: String,
    ) -> Result<Option<shoal_daemon_base::notifications::Alerted>> {
        if self.find(id).is_none() {
            return Ok(None);
        }
        let alert = shoal_daemon_base::alerts::NewAlert::shoal(kind, About::default(), message);
        shoal_daemon_base::alerts::insert(tx, Some(id), &alert, false)?;
        Ok(Some(shoal_daemon_base::notifications::Alerted {
            wakes: shoal_daemon_base::signals::Wake::Messages.into(),
            user: false,
        }))
    }
}
