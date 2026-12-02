//! Reading the daemon's change log, a page of entries at a time.
use anyhow::Result;
use shoal_protocol::{
    change_log::{Entry, EntryClass, EntryQuery, Sequence},
    protocol::DaemonMethod,
    space_names::SpaceSelector,
};

use crate::connection::{Daemon, request};

/// How many entries each request asks for.
const PAGE: u32 = 500;

/// The entries of this machine's change log that `query` returns, oldest
/// first.
pub async fn entries(daemon: &impl Daemon, query: EntryQuery) -> Result<Vec<Entry>> {
    request(daemon, DaemonMethod::ChangeLog(query)).await
}

/// The entries after a sequence number, of a space and a class, read a
/// page at a time, oldest first.
pub struct Entries {
    query: EntryQuery,
    page: std::vec::IntoIter<Entry>,
}

impl Entries {
    pub fn new(after: Sequence, space: Option<SpaceSelector>, class: Option<EntryClass>) -> Self {
        let query = EntryQuery {
            after,
            space,
            class,
            limit: PAGE,
        };
        Self {
            query,
            page: Vec::new().into_iter(),
        }
    }

    /// The next entry, or none once the log holds no more.
    pub async fn next(&mut self, daemon: &impl Daemon) -> Result<Option<Entry>> {
        if self.page.as_slice().is_empty() {
            self.page = entries(daemon, self.query.clone()).await?.into_iter();
        }
        let next = self.page.next();
        if let Some(entry) = &next {
            self.query.after = entry.sequence;
        }
        Ok(next)
    }

    /// The sequence number of the last entry read, which a read resumes
    /// after.
    pub fn cursor(&self) -> Sequence {
        self.query.after
    }
}
