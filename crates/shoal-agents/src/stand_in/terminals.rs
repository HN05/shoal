//! The terminal hosts, which record the keys typed into their places.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::sessions::Origin;

use super::Recorded;
use crate::daemon::Terminals;

impl Terminals for Recorded {
    fn send_keys<'a>(&'a self, place: &'a Origin, keys: &'a str) -> BoxFuture<'a, Result<()>> {
        self.typed
            .lock()
            .unwrap()
            .push((place.clone(), keys.to_owned()));
        Box::pin(async { Ok(()) })
    }
}
