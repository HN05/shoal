//! What the user is told, which no test reads.
use futures_util::future::BoxFuture;
use shoal_daemon_base::notifications::About;
use shoal_protocol::alerts::AlertKind;

use super::Recorded;
use crate::daemon::Notices;

impl Notices for Recorded {
    fn notify(&self, _about: About, _kind: AlertKind, _message: String) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}
