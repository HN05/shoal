use std::convert::Infallible;

use super::{Replica, ReplicaBatch, ReplicaContents};

/// A replica's storage. Its futures need no runtime of their own, so a
/// browser's and a native runtime's both drive them.
pub trait ReplicaStore {
    type Error;

    fn load(&self) -> impl Future<Output = Result<ReplicaContents, Self::Error>>;

    fn write(&mut self, batch: &ReplicaBatch) -> impl Future<Output = Result<(), Self::Error>>;
}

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
