//! Alerts sent up, which the fixture keeps.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;

use super::Recorded;
use crate::daemon::Alerts;

impl Alerts for Recorded {
    fn send_up<'a>(&'a self, _: &'a Caller, message: String) -> BoxFuture<'a, Result<()>> {
        self.0.sent_up.lock().unwrap().push(message);
        self.0.acted.notify_waiters();
        Box::pin(async { Ok(()) })
    }
}
