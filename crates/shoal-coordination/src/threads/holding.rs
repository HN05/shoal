use anyhow::{Result, ensure};
use shoal_protocol::threads::{Thread, ThreadNumber};

use super::holds::{self, Keeper};
use super::{party_numbers, records};
use crate::{Coordination, daemon::Daemon, scope::Caller};

impl Coordination {
    /// The caller's space numbers the thread from then on, so it can still
    /// select the thread once every space that numbered it is gone.
    pub async fn hold_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        reason: Option<String>,
    ) -> Result<Thread> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        let (id, space, outside) = (thread.id, caller.space_id.clone(), self.records.clone());
        (self.store)
            .write(move |tx| {
                super::ensure_staying(tx, &*outside, id)?;
                let keeper = Keeper::party(&tx.state(), &space);
                holds::place(tx, id, keeper, reason);
                party_numbers::join(tx, id, &space)?;
                records::reread(tx, id)
            })
            .await
    }

    /// The thread stays until the removal of a space that numbers it ends it.
    pub async fn release_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
    ) -> Result<Thread> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        let (id, space, outside) = (thread.id, caller.space_id.clone(), self.records.clone());
        let selector = thread.number.thread();
        (self.store)
            .write(move |tx| {
                super::ensure_staying(tx, &*outside, id)?;
                let keeper = Keeper::party(&tx.state(), &space);
                ensure!(
                    holds::release(tx, id, &keeper),
                    "{selector} has no hold of yours to release; `shoal view {selector}` lists \
                     its holds"
                );
                records::reread(tx, id)
            })
            .await
    }
}

#[cfg(test)]
mod tests;
