//! Shoal's log: every space's events, removed spaces' included until they
//! expire, with Shoal's own.
use anyhow::Result;

use super::log_reader::{Journal, Shown, newest_shown};
use crate::store::Store;
use shoal_protocol::log::LogFilter;

/// The newest `limit` events of Shoal's log that `filter` shows, oldest
/// first.
pub async fn read(store: &Store, filter: LogFilter, limit: u32) -> Result<Shown> {
    store
        .read_log(move |tx| newest_shown(tx, Journal::Shoal, filter, limit))
        .await
}

#[cfg(test)]
mod tests;
