//! Reading this machine's change log for the user, a page of entries at a
//! time, each body decoded from MessagePack, and the records its live
//! state holds.
use anyhow::{Context, Result, ensure};
use shoal_protocol::change_log::{
    Entry, EntryClass, EntryQuery, Record, RecordLine, Sequence, StateAt,
};
use shoal_store::log;

use super::Manager;

/// The most entries one request returns. A client reads on after the last.
const LARGEST_PAGE: u32 = 1000;

impl Manager {
    pub(super) async fn copy_store(&self, destination: std::path::PathBuf) -> Result<()> {
        ensure!(
            destination.is_absolute(),
            "the database copy needs an absolute path"
        );
        self.store
            .read_log(move |read| {
                let parent = destination
                    .parent()
                    .context("missing database copy directory")?;
                let directory = tempfile::tempdir_in(parent)?;
                let file = tempfile::NamedTempFile::new_in(directory.path())?;
                read.backup_to(file.path())?;
                file.persist_noclobber(&destination)
                    .with_context(|| format!("save database copy at {}", destination.display()))?;
                Ok(())
            })
            .await
    }

    /// The entries of the log that `query` returns, of the space it names
    /// whether that space exists or was removed.
    pub(super) async fn change_log(&self, query: EntryQuery) -> Result<Vec<Entry>> {
        let space = match &query.space {
            Some(selector) => Some(self.log_space(selector).await?),
            None => None,
        };
        let query = log::Query {
            space,
            class: query.class,
            ..log::Query::after(query.after, query.limit.min(LARGEST_PAGE))
        };
        let read = (self.store).read_log(move |db| {
            refuse_forgotten(&query, log::forgotten(db, EntryClass::State)?)?;
            log::entries(db, &query)
        });
        read.await?.into_iter().map(entry).collect()
    }

    /// The live state's sequence number, then every record it holds.
    pub(super) fn live_records(&self) -> Result<Vec<RecordLine>> {
        let state = self.store.state();
        let at = RecordLine::State(StateAt {
            sequence: state.sequence(),
        });
        let records = (state.dump()?.into_iter()).map(|(kind, key, record)| {
            RecordLine::Record(Record {
                kind: kind.to_owned(),
                key: key.as_str().to_owned(),
                record,
            })
        });
        Ok(std::iter::once(at).chain(records).collect())
    }
}

/// Refuse a read of state entries after a cursor that retention passed,
/// through `forgotten`: the reader missed changes the log no longer keeps,
/// and resyncs.
fn refuse_forgotten(query: &log::Query, forgotten: Sequence) -> Result<()> {
    if query.class.is_some_and(|class| class != EntryClass::State) {
        return Ok(());
    }
    ensure!(
        query.after >= forgotten,
        "the log no longer keeps the state entries after {}, through {forgotten}: read the \
         records they led to with `shoal daemon dump --records`, then the entries after the \
         sequence number those name",
        query.after
    );
    Ok(())
}

/// `read` as the protocol carries it, its body decoded as JSON.
fn entry(read: log::Entry) -> Result<Entry> {
    let header = read.header;
    let body = read.body.map(|body| body.json()).transpose()?;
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
        block: header.block,
        body,
    })
}

#[cfg(test)]
mod tests;
