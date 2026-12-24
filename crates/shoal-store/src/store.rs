use std::{
    panic::Location,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result};
use rusqlite::Connection;
use shoal_protocol::profile::{self, Kind, Source};

use crate::watches::{Interest, Watch};
use crate::{Read, Schemas, Write, log::Sequence, state::State};
use tokio::sync::watch;
use worker::Access;

#[cfg(test)]
mod benchmark;
mod exclusive;
mod live;
mod opening;
mod pairing;
mod readers;
mod snapshotting;
mod syncing;
mod worker;

pub(crate) use live::{Live, Taken};

/// Tests skip the syncs.
#[derive(Clone, Copy)]
pub(crate) enum Syncs {
    Kept,
    Skipped,
}

#[derive(Clone)]
pub struct Store {
    worker: Arc<worker::Worker>,
    readers: Arc<readers::Readers>,
    queued_writes: pairing::QueuedWrites,
    schemas: Schemas,
    live: Arc<Live>,
    snapshots: Arc<snapshotting::Snapshots>,
    log_file: Arc<syncing::LogFile>,
}

fn open_database(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags_and_vfs(path, rusqlite::OpenFlags::default(), "unix-excl")
}

impl Store {
    /// Migrates without changing active operations. A build with
    /// `test-support`, which only tests enable, skips the syncs, as do the
    /// daemons other crates' tests run.
    pub async fn open(path: PathBuf, schemas: Schemas) -> Result<Self> {
        let syncs = match cfg!(any(test, feature = "test-support")) {
            true => Syncs::Skipped,
            false => Syncs::Kept,
        };
        Self::open_with(path, schemas, syncs).await
    }

    pub(crate) async fn open_with(path: PathBuf, schemas: Schemas, syncs: Syncs) -> Result<Self> {
        let worker = worker::Worker::start(path.clone(), syncs)?;
        let log_file = Arc::new(syncing::LogFile::beside(&path, syncs));
        let all = crate::schema::with_core(schemas);
        // The migration opens its own transaction: tests migrate plain
        // connections.
        let open = move |db: &mut Connection| opening::open(db, &all);
        let (opened, _) = worker.run(Access::Write, open).await?;
        let live = Arc::new(opened.context("open Shoal state database")?);
        let snapshots = Arc::new(snapshotting::Snapshots::start(&worker, &live));
        let store = Self {
            worker,
            readers: Arc::new(readers::Readers::new(path)),
            queued_writes: pairing::QueuedWrites::default(),
            schemas,
            live,
            snapshots,
            log_file,
        };
        store.publish_log_end().await?;
        Ok(store)
    }

    /// As each commit that appends does, for a store that opens without one.
    async fn publish_log_end(&self) -> Result<()> {
        let published = self.worker.published.clone();
        let publish = move |db: &mut Connection| {
            worker::publish_sequence(db, &published);
            Ok(())
        };
        self.run(publish).await
    }

    /// Builds it off the store's thread, then inserts it in one write, which
    /// replaces the older ones.
    pub async fn take_snapshot(&self) -> Result<()> {
        snapshotting::take(&self.worker, &self.live).await
    }

    /// Read without waiting for the store's thread.
    pub fn state(&self) -> Arc<State> {
        self.live.state()
    }

    pub fn state_version(&self) -> i64 {
        crate::state_version(self.schemas)
    }

    /// Waits for queue space. Only the store's own code reaches the raw
    /// connection: the migration opens its own transaction, since tests migrate
    /// plain connections.
    #[track_caller]
    pub(crate) fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> impl Future<Output = Result<T>> + Send + '_ {
        self.timed(Location::caller(), Access::Write, operation)
    }

    /// Run once in an immediate transaction that commits when the operation
    /// succeeds and rolls back when it fails.
    #[track_caller]
    pub fn write<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Write<'_>) -> Result<T> + Send + 'static,
    ) -> impl Future<Output = Result<T>> + Send + '_ {
        let live = self.live.clone();
        let write = |db: &mut Connection| write_transaction(db, live, operation);
        self.timed(Location::caller(), Access::Write, write)
    }

    /// [`Self::write`], queued before this returns, so it runs after every
    /// operation queued before and before every one queued after, as a
    /// `Drop` that cannot wait needs. None when the queue is full or shut
    /// down; the result arrives once the write ran.
    #[track_caller]
    pub fn try_queue_write<T, F>(
        &self,
        operation: F,
    ) -> Option<impl Future<Output = Result<T>> + Send + 'static + use<T, F>>
    where
        T: Send + 'static,
        F: FnOnce(&Write<'_>) -> Result<T> + Send + 'static,
    {
        self.try_queue(Location::caller(), operation)
    }

    /// The future borrows nothing of the store, so the write it waits for
    /// may outlive the store's handle.
    fn try_queue<T, F>(
        &self,
        caller: &'static Location<'static>,
        operation: F,
    ) -> Option<impl Future<Output = Result<T>> + Send + 'static + use<T, F>>
    where
        T: Send + 'static,
        F: FnOnce(&Write<'_>) -> Result<T> + Send + 'static,
    {
        let live = self.live.clone();
        let queued = self.queued_writes.begin();
        let write = move |db: &mut Connection| {
            let _queued = queued;
            write_transaction(db, live, operation)
        };
        let receive = (self.worker).try_run(Access::Write, write)?;
        Some(async move {
            let (result, timing) = receive.await.context("database worker failed")?;
            count(caller, timing);
            result
        })
    }

    /// Run once in an immediate transaction that the operation owns, for one
    /// that decides its own outcome: [`Write::commit`] keeps its changes, and
    /// dropping the transaction rolls them back, even when it succeeds.
    #[track_caller]
    pub fn write_committing<T: Send + 'static>(
        &self,
        operation: impl FnOnce(Write<'_>) -> Result<T> + Send + 'static,
    ) -> impl Future<Output = Result<T>> + Send + '_ {
        let live = self.live.clone();
        let write = |db: &mut Connection| operation(Write::begin_live(db, live)?);
        self.timed(Location::caller(), Access::Write, write)
    }

    /// Run once in a deferred transaction, so every query reads one snapshot,
    /// whose records [`Read::state`] holds. The connection is query-only,
    /// so a write fails instead of turning the read into a write.
    /// It sees every write whose result arrived, and every write
    /// [`Self::try_queue_write`] queued, before it began. It runs beside the
    /// store's thread, and on it only behind such a queued write or when it
    /// meets a commit whose records are not published yet.
    /// A read of records alone takes [`Self::state`] instead.
    #[track_caller]
    pub fn read<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Read<'_>) -> Result<T> + Send + 'static,
    ) -> impl Future<Output = Result<T>> + Send + '_ {
        let caller = Location::caller();
        async move {
            let operation = match self.queued_writes.any() {
                true => operation,
                false => match self.read_beside_writes(caller, operation).await? {
                    pairing::Paired::Read(value) => return Ok(value),
                    pairing::Paired::Unpublished(operation) => operation,
                },
            };
            let live = self.live.clone();
            let read = move |db: &mut Connection| read_with_state(db, &live, operation);
            self.timed(caller, Access::Read, read).await
        }
    }

    async fn read_beside_writes<T, F>(
        &self,
        caller: &'static Location<'static>,
        operation: F,
    ) -> Result<pairing::Paired<T, F>>
    where
        T: Send + 'static,
        F: FnOnce(&Read<'_>) -> Result<T> + Send + 'static,
    {
        let live = self.live.clone();
        let read = move |db: &Connection| pairing::read(db, &live, operation);
        let (result, timing) = self.readers.run(read).await?;
        count(caller, timing);
        result
    }

    /// Run once in a deferred transaction on one of the store's read-only
    /// connections, for a read of the log. It runs beside the store's
    /// thread, so history reads neither wait for writes nor hold them up.
    /// Its [`Read::state`] holds the records published before it began,
    /// so its tables hold at least what they name, and may hold later
    /// commits too.
    #[track_caller]
    pub fn read_log<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Read<'_>) -> Result<T> + Send + 'static,
    ) -> impl Future<Output = Result<T>> + Send + '_ {
        let caller = Location::caller();
        let state = self.live.state();
        async move {
            let read = move |db: &Connection| operation(&Read::new(db, state.as_ref().clone()));
            let (result, timing) = self.readers.run(read).await?;
            count(caller, timing);
            result
        }
    }

    /// Run once on one of the store's read-only connections, as
    /// [`Self::read_log`] does, over the records of `state`, which the
    /// caller took from an earlier commit: for a read of records that a
    /// version the caller holds must answer, and of history beside them,
    /// whose entries never change.
    #[track_caller]
    pub fn read_history_at<T: Send + 'static>(
        &self,
        state: Arc<State>,
        operation: impl FnOnce(&Read<'_>) -> Result<T> + Send + 'static,
    ) -> impl Future<Output = Result<T>> + Send + '_ {
        let caller = Location::caller();
        async move {
            let read = move |db: &Connection| operation(&Read::new(db, state.as_ref().clone()));
            let (result, timing) = self.readers.run(read).await?;
            count(caller, timing);
            result
        }
    }

    /// Puts every write whose result arrived on the disk, since a commit
    /// waits for no sync: before an effect that must not outlast its record,
    /// such as deleting files whose checkpoint only a record names. It runs
    /// off the store's thread, so no other operation waits for it.
    pub async fn sync(&self) -> Result<()> {
        syncing::sync(self.log_file.clone()).await
    }

    /// Each later [`Self::sync`] fails, as on a failing disk.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fail_syncs(&self) {
        self.log_file.fail();
    }

    /// Each write gives back at most [`FREED_PER_WRITE`] pages, so other
    /// operations run between them.
    pub async fn release_free_pages(&self) -> Result<()> {
        loop {
            let freed = self.write(|tx| free_pages(tx, FREED_PER_WRITE)).await?;
            if freed < FREED_PER_WRITE {
                return Ok(());
            }
        }
    }

    async fn timed<T: Send + 'static>(
        &self,
        caller: &'static Location<'static>,
        access: Access,
        operation: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (result, timing) = self.worker.run(access, operation).await?;
        count(caller, timing);
        result
    }

    /// Register before reading the initial state. Drain the watch before
    /// each subsequent read so a change during the read stays pending.
    pub fn watch_records(&self, interests: impl IntoIterator<Item = Interest>) -> Watch {
        self.live.watchers.register(interests)
    }

    pub fn watch_storage_full(&self) -> watch::Receiver<()> {
        self.worker.full.subscribe()
    }

    /// Each later commit's batch of changed records, in commit order. A
    /// receiver that falls behind misses the oldest ones, and learns so
    /// from its next receive.
    pub fn batches(&self) -> tokio::sync::broadcast::Receiver<std::sync::Arc<crate::Batch>> {
        self.live.batches.subscribe()
    }

    /// The sequence number of the log's last committed entry, which the
    /// worker publishes after each commit that appends, before the
    /// committing operation's caller receives its result.
    pub fn watch_log(&self) -> watch::Receiver<Sequence> {
        self.worker.published.subscribe()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn record_watchers(&self) -> usize {
        self.live.watchers.count()
    }

    /// Every operation fails once shutdown has begun.
    pub fn is_shut_down(&self) -> bool {
        self.worker.is_shut_down()
    }

    pub async fn shutdown(&self) {
        if self.snapshots.stop()
            && !self.is_shut_down()
            && self.live.unsnapshotted()
            && let Err(error) = self.take_snapshot().await
        {
            eprintln!("shoal: the store took no snapshot at shutdown: {error:#}");
        }
        self.close().await;
    }

    /// Ends the store as a crash does, without the snapshot a clean shutdown
    /// takes.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn halt(&self) {
        self.snapshots.stop();
        self.close().await;
    }

    async fn close(&self) {
        self.readers.close().await;
        self.worker.shutdown().await;
    }
}

/// A few MiB, which takes the store's thread for milliseconds.
const FREED_PER_WRITE: i64 = 1024;

/// Returns how many it gave back.
pub(crate) fn free_pages(tx: &Write<'_>, most: i64) -> Result<i64> {
    let free = || tx.query_row("PRAGMA freelist_count", [], |row| row.get::<_, i64>(0));
    let before = free()?;
    // The pragma frees one page each step.
    let mut freeing = tx.prepare(&format!("PRAGMA incremental_vacuum({most})"))?;
    let mut steps = freeing.query([])?;
    while steps.next()?.is_some() {}
    Ok(before - free()?)
}

fn count(caller: &'static Location<'static>, timing: worker::Timing) {
    profile::step(Kind::StoreQueue, timing.queue, || Source::Line(caller));
    profile::step(Kind::StoreRun, timing.run, || Source::Line(caller));
}

pub(crate) fn write_transaction<T>(
    db: &mut Connection,
    live: Arc<Live>,
    operation: impl FnOnce(&Write<'_>) -> Result<T>,
) -> Result<T> {
    let write = Write::begin_live(db, live)?;
    let value = operation(&write)?;
    write.commit()?;
    Ok(value)
}

/// The store's thread publishes each write before it runs the next
/// operation, so the records are those of the commit the transaction reads.
fn read_with_state<T>(
    db: &mut Connection,
    live: &Live,
    operation: impl FnOnce(&Read<'_>) -> Result<T>,
) -> Result<T> {
    read_transaction(db, |tx| operation(&Read::new(tx, (*live.state()).clone())))
}

fn read_transaction<T>(
    db: &mut Connection,
    operation: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    let tx = db.transaction()?;
    let value = operation(&tx)?;
    tx.commit()?;
    Ok(value)
}

#[cfg(test)]
mod tests;
