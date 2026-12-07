//! The terminal hosts that keep the places agents run in.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Terminals;
use shoal_protocol::sessions::Origin;

use crate::daemon::Manager;

impl Terminals for Manager {
    fn send_keys<'a>(&'a self, place: &'a Origin, keys: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(crate::terminal::send_keys(place, keys))
    }
}
