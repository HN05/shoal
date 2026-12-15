use anyhow::Result;
use shoal_protocol::{
    change_log::{Entry, EntryClass, EntryQuery, RecordLine, Sequence},
    protocol::DaemonMethod,
    space_names::SpaceSelector,
};

use crate::connection::{Daemon, request};

const PAGE: u32 = 500;

pub async fn copy_store(daemon: &impl Daemon, destination: std::path::PathBuf) -> Result<()> {
    request(daemon, DaemonMethod::CopyStore { destination }).await
}

pub async fn entries(daemon: &impl Daemon, query: EntryQuery) -> Result<Vec<Entry>> {
    request(daemon, DaemonMethod::ChangeLog(query)).await
}

pub async fn records(daemon: &impl Daemon) -> Result<Vec<RecordLine>> {
    request(daemon, DaemonMethod::ChangeLogRecords).await
}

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

    pub async fn next(&mut self, daemon: &impl Daemon) -> Result<Option<Entry>> {
        if self.page.as_slice().is_empty() {
            self.page = entries(daemon, self.query.clone()).await?.into_iter();
        }
        let next = self.page.next();
        if let Some(entry) = &next {
            read_past(&mut self.query, entry);
        }
        Ok(next)
    }

    pub fn cursor(&self) -> Sequence {
        self.query.after
    }

    pub fn space(&self) -> Option<&SpaceSelector> {
        self.query.space.as_ref()
    }
}

/// A space selected by number takes the ID its entries name, so a later
/// page reads the same space even once another took the number.
fn read_past(query: &mut EntryQuery, entry: &Entry) {
    query.after = entry.sequence;
    if let (Some(selected), Some(space)) = (&mut query.space, &entry.space) {
        *selected = SpaceSelector::id(space);
    }
}

#[cfg(test)]
mod tests;
