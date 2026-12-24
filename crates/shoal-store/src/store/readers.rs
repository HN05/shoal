use super::*;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

const READERS: usize = 4;

pub(super) struct Readers {
    path: PathBuf,
    idle: Arc<Mutex<Vec<Connection>>>,
    permits: Arc<Semaphore>,
}

impl Readers {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            idle: Arc::default(),
            permits: Arc::new(Semaphore::new(READERS)),
        }
    }

    /// The read holds its place in the pool until it ends, even when its caller
    /// stops waiting for it.
    pub(super) async fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<(Result<T>, worker::Timing)> {
        let queued = Instant::now();
        let permit =
            (self.permits.clone().acquire_owned().await).context("the store is shut down")?;
        let (idle, path) = (self.idle.clone(), self.path.clone());
        let ran = tokio::task::spawn_blocking(move || {
            // Dropped last, so whoever takes every permit finds each
            // connection idle or closed.
            let _permit = permit;
            let started = Instant::now();
            let kept = idle.lock().unwrap().pop();
            let (connection, result) = read_on(kept, &path, operation);
            idle.lock().unwrap().extend(connection);
            let timing = worker::Timing {
                queue: started - queued,
                run: started.elapsed(),
            };
            (result, timing)
        });
        ran.await.context("a store reader failed")
    }

    /// Waits for the reads that were admitted, then closes their connections.
    pub(super) async fn close(&self) {
        let every = self.permits.acquire_many(READERS as u32).await;
        self.permits.close();
        self.idle.lock().unwrap().clear();
        drop(every);
    }
}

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

pub(super) fn connect(path: &Path) -> Result<Connection> {
    let db = super::open_database(path).context("open Shoal state database for reading")?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.set_prepared_statement_cache_capacity(super::worker::STATEMENT_CACHE_CAPACITY);
    db.pragma_update(None, "query_only", true)?;
    Ok(db)
}

#[cfg(test)]
mod tests;
