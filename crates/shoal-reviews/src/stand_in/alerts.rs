//! The alerts to the workspace's agents and its coordinator, which the
//! fixture records.
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::space_names::SpaceName;

use super::Recorded;
use crate::daemon::Alerts;

impl Alerts for Recorded {
    fn tell_space<'a>(
        &'a self,
        _id: &'a SpaceId,
        _kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, bool> {
        self.messages.lock().unwrap().push(message);
        self.requests.changed();
        Box::pin(async { true })
    }

    fn tell_coordinator<'a>(
        &'a self,
        _name: &'a SpaceName,
        _id: &'a SpaceId,
        _kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()> {
        self.notices.lock().unwrap().push(message);
        Box::pin(async {})
    }
}
