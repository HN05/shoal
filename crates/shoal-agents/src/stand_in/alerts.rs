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

    /// Tell a space the stand-in records, whose agent hears it.
    fn tell_space<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, bool> {
        let heard = self.find(id).is_some();
        if heard {
            self.told.lock().unwrap().push((id.clone(), kind, message));
        }
        Box::pin(async move { heard })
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
        _: &shoal_store::tree::TrackedAgents,
        alert: shoal_daemon_base::alerts::NewAlert,
    ) -> Result<shoal_daemon_base::notifications::Alerted> {
        let recorded = shoal_daemon_base::notifications::insert(tx, &alert)?;
        Ok(shoal_daemon_base::notifications::Alerted {
            user: recorded.new,
            ..Default::default()
        })
    }
}
