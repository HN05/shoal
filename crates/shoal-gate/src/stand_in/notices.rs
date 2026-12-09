//! What the user was told, which the fixture records.
use futures_util::future::BoxFuture;
use shoal_daemon_base::notifications::About;
use shoal_protocol::alerts::AlertKind;

use super::Recorded;
use crate::daemon::Notices;

impl Notices for Recorded {
    fn notify(&self, _about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()> {
        self.notified.lock().unwrap().push((kind, message));
        Box::pin(async {})
    }
}
