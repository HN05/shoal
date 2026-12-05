//! One connection owned by a blocking thread, behind a bounded queue.
use super::*;
use crate::log::Sequence;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot, watch};

const QUEUE_CAPACITY: usize = 128;
/// Parsed statements the connection keeps, the most recently used first:
/// enough for every statement that fills in a listed space, which a listing
/// runs once per space.
const STATEMENT_CACHE_CAPACITY: usize = 128;
/// The size SQLite truncates the write-ahead log to once a checkpoint has
/// copied all of it into the database. Without a limit, the file keeps the
/// largest size it ever reached, as while a long read held checkpoints off.
pub(super) const WAL_SIZE_LIMIT: i64 = 16 << 20;
type Job = Box<dyn FnOnce(&mut Option<Connection>, &Path, Syncs) + Send>;

/// Whether an operation's committed changes wake the waits on
/// [`Store::watch_changes`](super::Store::watch_changes).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Announce {
    Changes,
    /// For a transaction that only takes or releases claims, whose waits
    /// the claims' own signal wakes.
    Nothing,
}

/// How long an operation waited for the connection's thread, and how long
/// it ran there. The thread measures both with the system clock, since it
/// runs outside the async runtime.
pub(super) struct Timing {
    pub queue: Duration,
    pub run: Duration,
}

pub(super) struct Worker {
    sender: Mutex<Option<mpsc::Sender<Job>>>,
    stopped: watch::Receiver<()>,
    pub(super) changed: watch::Sender<()>,
    /// The sequence number of the log's last committed entry.
    pub(super) published: watch::Sender<Sequence>,
    #[cfg(test)]
    pub(super) opens: Arc<std::sync::atomic::AtomicU64>,
}

impl Worker {
    pub(super) fn start(path: PathBuf, syncs: Syncs) -> Result<Arc<Self>> {
        let (sender, mut receiver) = mpsc::channel::<Job>(QUEUE_CAPACITY);
        let (finished, stopped) = watch::channel(());
        std::thread::Builder::new()
            .name("shoal-sqlite".into())
            .spawn(move || {
                // Drop the completion sender only after SQLite has closed.
                let _finished = finished;
                let mut connection = None;
                while let Some(job) = receiver.blocking_recv() {
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        job(&mut connection, &path, syncs);
                    }));
                    // A panic or an unfinished raw transaction must not leak state
                    // into the next operation. Never replay the failed operation.
                    if outcome.is_err() || connection.as_ref().is_some_and(|db| !db.is_autocommit())
                    {
                        connection = None;
                    }
                }
            })
            .context("start database worker")?;
        Ok(Arc::new(Self {
            sender: Mutex::new(Some(sender)),
            stopped,
            changed: watch::channel(()).0,
            published: watch::channel(Sequence::START).0,
            #[cfg(test)]
            opens: Arc::default(),
        }))
    }

    /// Run `operation` on the connection's thread, with how long it waited
    /// there and how long it ran.
    pub(super) async fn run<T: Send + 'static>(
        &self,
        announce: Announce,
        operation: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<(Result<T>, Timing)> {
        let (job, receive) = self.job(announce, operation);
        // Callers are bounded by the daemon's client limit, so waiting for queue
        // space applies backpressure instead of failing ordinary requests.
        let sender = self
            .sender
            .lock()
            .unwrap()
            .clone()
            .context("database worker is shut down")?;
        sender
            .send(job)
            .await
            .map_err(|_| anyhow::anyhow!("database worker failed"))?;
        receive.await.context("database worker failed")
    }

    /// Queue `operation` without waiting for room, so it runs after every
    /// operation queued before and before every one queued after. None when
    /// the queue is full or shut down.
    pub(super) fn try_run<T: Send + 'static>(
        &self,
        announce: Announce,
        operation: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Option<oneshot::Receiver<(Result<T>, Timing)>> {
        let (job, receive) = self.job(announce, operation);
        let sender = self.sender.lock().unwrap().clone()?;
        sender.try_send(job).ok()?;
        Some(receive)
    }

    /// The job that runs `operation` on the worker, and where its result
    /// arrives with how long it waited and ran.
    fn job<T: Send + 'static>(
        &self,
        announce: Announce,
        operation: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> (Job, oneshot::Receiver<(Result<T>, Timing)>) {
        let (send, receive) = oneshot::channel();
        let changed = self.changed.clone();
        let published = self.published.clone();
        #[cfg(test)]
        let opens = self.opens.clone();
        let queued = Instant::now();
        let job = Box::new(
            move |connection: &mut Option<Connection>, path: &Path, syncs| {
                let started = Instant::now();
                let result = execute_operation(
                    connection,
                    path,
                    syncs,
                    Watches {
                        changed: &changed,
                        published: &published,
                        announce,
                    },
                    #[cfg(test)]
                    &opens,
                    operation,
                );
                let timing = Timing {
                    queue: started - queued,
                    run: started.elapsed(),
                };
                let _ = send.send((result, timing));
            },
        );
        (job, receive)
    }

    /// Whether the worker accepts no more work.
    pub(super) fn is_shut_down(&self) -> bool {
        self.sender.lock().unwrap().is_none()
    }

    /// Stop accepting work and wait for admitted operations and connection close.
    /// Cancellation of a caller does not cancel or retry its admitted operation.
    pub(super) async fn shutdown(&self) {
        self.sender.lock().unwrap().take();
        let mut stopped = self.stopped.clone();
        let _ = stopped.changed().await;
    }
}

/// What an operation's changes publish.
struct Watches<'a> {
    changed: &'a watch::Sender<()>,
    published: &'a watch::Sender<Sequence>,
    announce: Announce,
}

/// Run one admitted operation on the worker thread, opening the connection when
/// needed and publishing a change before the caller receives the result.
fn execute_operation<T>(
    connection: &mut Option<Connection>,
    path: &Path,
    syncs: Syncs,
    watches: Watches<'_>,
    #[cfg(test)] opens: &std::sync::atomic::AtomicU64,
    operation: impl FnOnce(&mut Connection) -> Result<T>,
) -> Result<T> {
    let db = match connection {
        Some(db) => db,
        None => {
            let db = connection.insert(connect(path, syncs)?);
            #[cfg(test)]
            opens.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            db
        }
    };
    let before = db.total_changes();
    let result = operation(db);
    if db.total_changes() != before {
        publish_sequence(db, watches.published);
        if watches.announce == Announce::Changes {
            watches.changed.send_replace(());
        }
    }
    result
}

/// Publish the sequence number of the log's last committed entry when it
/// moved. An unfinished transaction, which the worker discards, publishes
/// nothing, and neither does a rolled-back one, which leaves it as it was.
pub(super) fn publish_sequence(db: &Connection, published: &watch::Sender<Sequence>) {
    if !db.is_autocommit() {
        return;
    }
    // A failed read leaves the last publication, which the next write's
    // corrects.
    if let Ok(last) = crate::log::last_sequence(db) {
        published.send_if_modified(|sequence| std::mem::replace(sequence, last) != last);
    }
}

fn connect(path: &Path, syncs: Syncs) -> Result<Connection> {
    let db = Connection::open(path).context("open Shoal state database")?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.set_prepared_statement_cache_capacity(STATEMENT_CACHE_CAPACITY);
    crate::journal::register(&db)?;
    // Before the pragmas below, which write a new database's first pages
    // and would sync them.
    if let Syncs::Skipped = syncs {
        db.pragma_update(None, "synchronous", "OFF")?;
    }
    // A new database takes incremental auto-vacuum only before WAL writes
    // its first page. WAL lets the readers run beside this connection.
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
        PRAGMA auto_vacuum=INCREMENTAL;",
    )?;
    db.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))?;
    db.pragma_update(None, "journal_size_limit", WAL_SIZE_LIMIT)?;
    Ok(db)
}

#[cfg(test)]
mod tests;
