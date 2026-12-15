//! A small pool of read-only connections that serve reads of the log
//! beside the store's thread, which WAL lets run while it writes.
use super::*;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

/// How many reads run at once.
const READERS: usize = 4;

pub(super) struct Readers {
    path: PathBuf,
    idle: Mutex<Vec<Connection>>,
    permits: Arc<Semaphore>,
}

impl Readers {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            idle: Mutex::default(),
            permits: Arc::new(Semaphore::new(READERS)),
        }
    }

    /// Run `operation` in a deferred transaction on an idle connection, or
    /// a new one, on a blocking thread, with how long it waited for a
    /// connection and how long it ran. The read holds its place in the pool
    /// until it ends, even when its caller stops waiting for it.
    pub(super) async fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<(Result<T>, worker::Timing)> {
        let queued = Instant::now();
        let permit =
            (self.permits.clone().acquire_owned().await).context("the store is shut down")?;
        let idle = self.idle.lock().unwrap().pop();
        let path = self.path.clone();
        let ran = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let started = Instant::now();
            let (connection, result) = read_on(idle, &path, operation);
            let timing = worker::Timing {
                queue: started - queued,
                run: started.elapsed(),
            };
            (connection, result, timing)
        });
        let (connection, result, timing) = ran.await.context("a store reader failed")?;
        if let Some(db) = connection
            && !self.permits.is_closed()
        {
            self.idle.lock().unwrap().push(db);
        }
        Ok((result, timing))
    }

    /// Take no more reads, and close the idle connections. A read that
    /// runs closes its own once it ends.
    pub(super) fn close(&self) {
        self.permits.close();
        self.idle.lock().unwrap().clear();
    }
}

/// Run `operation` on `idle`, or on a new connection to `path`, with the
/// connection to keep: none when it failed to open.
fn read_on<T>(
    idle: Option<Connection>,
    path: &Path,
    operation: impl FnOnce(&Connection) -> Result<T>,
) -> (Option<Connection>, Result<T>) {
    let mut db = match idle.map_or_else(|| connect(path), Ok) {
        Ok(db) => db,
        Err(error) => return (None, Err(error)),
    };
    let result = read_transaction(&mut db, operation);
    (Some(db), result)
}

/// A connection that only reads, so a write through it fails.
pub(super) fn connect(path: &Path) -> Result<Connection> {
    let db = super::open_database(path).context("open Shoal state database for reading")?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.set_prepared_statement_cache_capacity(super::worker::STATEMENT_CACHE_CAPACITY);
    db.pragma_update(None, "query_only", true)?;
    Ok(db)
}

#[cfg(test)]
mod tests;
