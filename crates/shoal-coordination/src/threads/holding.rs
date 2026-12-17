use anyhow::{Result, ensure};
use shoal_protocol::threads::{Thread, ThreadNumber};

use super::holds::{self, Keeper};
use super::{party_numbers, records};
use crate::{Coordination, daemon::Daemon, scope::Caller};

impl Coordination {
    /// Keep the thread `number`, which `caller` reads, whatever its
    /// holders, with `reason`, until `caller`'s party releases it: the
    /// thread as the hold leaves it. A space of this machine numbers the
    /// thread from then on, so it can still select the thread once every
    /// space that numbered it is gone.
    pub async fn hold_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        reason: Option<String>,
    ) -> Result<Thread> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        let (id, space) = (thread.id, caller.space_id.clone());
        (self.store)
            .write(move |tx| {
                let keeper = Keeper::party(&tx.state(), &space);
                holds::place(tx, id, keeper, reason);
                party_numbers::join(tx, id, &space)?;
                records::reread(tx, id)
            })
            .await
    }

    /// Release the hold of `caller`'s party on the thread `number`, which
    /// it reads: the thread as the release leaves it. The thread stays
    /// until the removal of a space that numbers it ends it.
    pub async fn release_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
    ) -> Result<Thread> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        let (id, space) = (thread.id, caller.space_id.clone());
        let selector = thread.number.thread();
        (self.store)
            .write(move |tx| {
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
