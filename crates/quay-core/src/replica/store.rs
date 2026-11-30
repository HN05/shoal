//! Where a client without a daemon of its own keeps its replica between
//! runs, such as SQLite on iOS or IndexedDB in a browser.
use std::convert::Infallible;

use super::{Replica, ReplicaBatch, ReplicaContents};

/// A replica's storage. Its futures need no runtime of their own, so a
/// browser's and a native runtime's both drive them.
pub trait ReplicaStore {
    type Error;

    /// Everything stored, which the client draws until its sources report.
    fn load(&self) -> impl Future<Output = Result<ReplicaContents, Self::Error>>;

    /// Store `batch` whole, or none of it.
    fn write(&mut self, batch: &ReplicaBatch) -> impl Future<Output = Result<(), Self::Error>>;
}

/// A store in memory, which keeps the replica as long as the process runs.
#[derive(Debug, Clone, Default)]
pub struct MemoryStore {
    replica: Replica,
}

impl ReplicaStore for MemoryStore {
    type Error = Infallible;

    async fn load(&self) -> Result<ReplicaContents, Infallible> {
        Ok(self.replica.contents())
    }

    async fn write(&mut self, batch: &ReplicaBatch) -> Result<(), Infallible> {
        self.replica.apply(batch);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
