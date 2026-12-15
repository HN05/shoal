//! The store: the one connection to the state database that writes, which
//! a blocking worker owns, the read-only connections that read the log
//! beside it, the live state its writes publish, and the transactions
//! operations run in on them.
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
use worker::{Access, Announce};

#[cfg(test)]
mod benchmark;
mod live;
mod opening;
mod readers;
mod snapshotting;
mod worker;

pub(crate) use live::{Live, Taken};

/// Whether the store's commits sync to disk, which tests skip.
#[derive(Clone, Copy)]
pub(crate) enum Syncs {
    Kept,
    Skipped,
}

#[derive(Clone)]
pub struct Store {
    worker: Arc<worker::Worker>,
    readers: Arc<readers::Readers>,
    schemas: Schemas,
    live: Arc<Live>,
    /// The task that takes a snapshot once the log's tail outgrows the
    /// last one, until shutdown or the last handle goes.
    snapshots: Arc<snapshotting::Snapshots>,
}

fn open_database(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags_and_vfs(path, rusqlite::OpenFlags::default(), "unix-excl")
}

impl Store {
    /// Open persistence and migrate core and `schemas` without changing
    /// active operations. A build with `test-support`, which only tests
    /// enable, skips the syncs, as do the daemons other crates' tests run.
    pub async fn open(path: PathBuf, schemas: Schemas) -> Result<Self> {
        let syncs = match cfg!(any(test, feature = "test-support")) {
            true => Syncs::Skipped,
            false => Syncs::Kept,
        };
        Self::open_with(path, schemas, syncs).await
    }

    pub(crate) async fn open_with(path: PathBuf, schemas: Schemas, syncs: Syncs) -> Result<Self> {
        let worker = worker::Worker::start(path.clone(), syncs)?;
        let all = crate::schema::with_core(schemas);
        // The migration opens its own transaction: tests migrate plain
        // connections.
        let open = move |db: &mut Connection| opening::open(db, &all);
        let (opened, _) = worker.run(Access::Write(Announce::Changes), open).await?;
        let live = Arc::new(opened.context("open Shoal state database")?);
        let snapshots = Arc::new(snapshotting::Snapshots::start(&worker, &live));
        let store = Self {
            worker,
            readers: Arc::new(readers::Readers::new(path)),
            schemas,
            live,
            snapshots,
        };
        store.publish_log_end().await?;
        Ok(store)
    }

    /// Publish the sequence number of the log's last entry, as each commit
    /// that appends does, for a store that opens without one.
    async fn publish_log_end(&self) -> Result<()> {
        let published = self.worker.published.clone();
        let publish = move |db: &mut Connection| {
            worker::publish_sequence(db, &published);
            Ok(())
        };
        self.run(publish).await
    }

    /// Take a snapshot of the live state: build it off the store's thread,
    /// then insert it in one write, which replaces the older ones.
    pub async fn take_snapshot(&self) -> Result<()> {
        snapshotting::take(&self.worker, &self.live).await
    }

    /// The live state as the last commit published it, read without
    /// waiting for the store's thread.
    pub fn state(&self) -> Arc<State> {
        self.live.state()
    }

    /// The version of the state this build writes, as
    /// [`state_version`](crate::state_version) gives it.
    pub fn state_version(&self) -> i64 {
        crate::state_version(self.schemas)
    }

    /// Run once on the connection's blocking worker, waiting for queue space.
    /// Only the store's own code reaches the raw connection: the migration
    /// opens its own transaction, since tests migrate plain connections.
    #[track_caller]
    pub(crate) fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> impl Future<Output = Result<T>> + Send + '_ {
        self.timed(
            Location::caller(),
            Access::Write(Announce::Changes),
            operation,
        )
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
        self.timed(Location::caller(), Access::Write(Announce::Changes), write)
    }

    /// [`Self::write`] for a transaction that only takes or releases
    /// claims: its commit wakes no wait on [`Self::watch_changes`], since
    /// a wait for a claim wakes through the claims' own signal.
    #[track_caller]
    pub fn write_unannounced<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Write<'_>) -> Result<T> + Send + 'static,
    ) -> impl Future<Output = Result<T>> + Send + '_ {
        let live = self.live.clone();
        let write = |db: &mut Connection| write_transaction(db, live, operation);
        self.timed(Location::caller(), Access::Write(Announce::Nothing), write)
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
        self.try_queue(Location::caller(), Announce::Changes, operation)
    }

    /// [`Self::write_unannounced`], queued before this returns, so it runs
    /// after every operation queued before and before every one queued
    /// after, as a `Drop` that cannot wait needs. None when the queue is
    /// full or shut down; the result arrives once the write ran.
    #[track_caller]
    pub fn try_queue_write_unannounced<T, F>(
        &self,
        operation: F,
    ) -> Option<impl Future<Output = Result<T>> + Send + 'static + use<T, F>>
    where
        T: Send + 'static,
        F: FnOnce(&Write<'_>) -> Result<T> + Send + 'static,
    {
        self.try_queue(Location::caller(), Announce::Nothing, operation)
    }

    /// The future borrows nothing of the store, so the write it waits for
    /// may outlive the store's handle.
    fn try_queue<T, F>(
        &self,
        caller: &'static Location<'static>,
        announce: Announce,
        operation: F,
    ) -> Option<impl Future<Output = Result<T>> + Send + 'static + use<T, F>>
    where
        T: Send + 'static,
        F: FnOnce(&Write<'_>) -> Result<T> + Send + 'static,
    {
        let live = self.live.clone();
        let write = |db: &mut Connection| write_transaction(db, live, operation);
        let receive = (self.worker).try_run(Access::Write(announce), write)?;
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
        self.timed(Location::caller(), Access::Write(Announce::Changes), write)
    }

    /// Run once in a deferred transaction, so every query reads one snapshot,
    /// whose records [`Read::state`] holds. The connection is query-only,
    /// so a write fails instead of turning the read into a write.
    /// A read of records alone takes [`Self::state`] instead, without
    /// waiting for the store's thread.
    #[track_caller]
    pub fn read<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Read<'_>) -> Result<T> + Send + 'static,
    ) -> impl Future<Output = Result<T>> + Send + '_ {
        let live = self.live.clone();
        self.timed(Location::caller(), Access::Read, move |db| {
            read_with_state(db, &live, operation)
        })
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

    /// Give the pages that deletions freed back to the file system, as the
    /// store's incremental auto-vacuum keeps them for, in writes of at most
    /// [`FREED_PER_WRITE`] pages, so other operations run between them.
    pub async fn release_free_pages(&self) -> Result<()> {
        loop {
            let freed = self.write(|tx| free_pages(tx, FREED_PER_WRITE)).await?;
            if freed < FREED_PER_WRITE {
                return Ok(());
            }
        }
    }

    /// Run `operation` on the worker, counting its wait there and its run
    /// as steps of the unit of work this task does, named by `caller`.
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

    /// Changed after each commit that changed a row, except one that
    /// [`Self::write_unannounced`] makes.
    pub fn watch_changes(&self) -> watch::Receiver<()> {
        self.worker.changed.subscribe()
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

    /// How many waits watch the store's changes now, which tells a test
    /// that a wait it started waits.
    #[cfg(any(test, feature = "test-support"))]
    pub fn change_watchers(&self) -> usize {
        self.worker.changed.receiver_count()
    }

    /// Whether [`Self::shutdown`] has begun, after which every operation
    /// fails.
    pub fn is_shut_down(&self) -> bool {
        self.worker.is_shut_down()
    }

    /// Take a last snapshot, as a clean shutdown does, then stop.
    pub async fn shutdown(&self) {
        if self.snapshots.stop()
            && !self.is_shut_down()
            && self.live.unsnapshotted()
            && let Err(error) = self.take_snapshot().await
        {
            eprintln!("shoal: the store took no snapshot at shutdown: {error:#}");
        }
        self.readers.close();
        self.worker.shutdown().await;
    }
}

/// The most pages one write of [`Store::release_free_pages`] gives back: a
/// few MiB, which takes the store's thread for milliseconds.
const FREED_PER_WRITE: i64 = 1024;

/// Give back at most `most` of the pages deletions freed in `tx`'s store,
/// and say how many it gave back.
pub(crate) fn free_pages(tx: &Write<'_>, most: i64) -> Result<i64> {
    let free = || tx.query_row("PRAGMA freelist_count", [], |row| row.get::<_, i64>(0));
    let before = free()?;
    // The pragma frees one page each step.
    let mut freeing = tx.prepare(&format!("PRAGMA incremental_vacuum({most})"))?;
    let mut steps = freeing.query([])?;
    while steps.next()?.is_some() {}
    Ok(before - free()?)
}

/// Count how long an operation of `caller` waited for the worker and ran
/// there as steps of the unit of work this task does.
fn count(caller: &'static Location<'static>, timing: worker::Timing) {
    profile::step(Kind::StoreQueue, timing.queue, || Source::Line(caller));
    profile::step(Kind::StoreRun, timing.run, || Source::Line(caller));
}

/// Run `operation` in an immediate transaction on `db`, committing when it
/// succeeds.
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

/// Run `operation` in a deferred transaction on `db`, with the records
/// `live` holds. The store's thread publishes each write before it runs the
/// next operation, so they are those of the commit the transaction reads.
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
