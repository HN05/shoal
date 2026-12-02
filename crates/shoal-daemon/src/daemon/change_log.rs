//! Reading this machine's change log for the user, a page of entries at a
//! time, each body decoded from MessagePack.
use anyhow::Result;
use shoal_protocol::change_log::{Entry, EntryQuery};
use shoal_store::log;

use super::Manager;

/// The most entries one request returns. A client reads on after the last.
const LARGEST_PAGE: u32 = 1000;

impl Manager {
    /// The entries of the log that `query` returns, of the space it names
    /// whether that space exists or was removed.
    pub(super) async fn change_log(&self, query: EntryQuery) -> Result<Vec<Entry>> {
        let space = match &query.space {
            Some(selector) => Some(self.log_space(selector).await?),
            None => None,
        };
        let query = log::Query {
            after: query.after,
            space,
            class: query.class,
            limit: query.limit.min(LARGEST_PAGE),
        };
        let read = (self.store).read_log(move |db| log::entries(db, &query));
        read.await?.into_iter().map(entry).collect()
    }
}

/// `read` as the protocol carries it, its body decoded as JSON.
fn entry(read: log::Entry) -> Result<Entry> {
    let header = read.header;
    let body = (read.body)
        .map(|body| body.decode::<serde_json::Value>())
        .transpose()?;
    Ok(Entry {
        sequence: header.sequence,
        at: header.at,
        class: header.class,
        kind: header.kind,
        key: header.key,
        space: header.space,
        thread: header.thread,
        dictionary: header.dictionary,
        compressed: header.compressed,
        body,
    })
}

#[cfg(test)]
mod tests;
