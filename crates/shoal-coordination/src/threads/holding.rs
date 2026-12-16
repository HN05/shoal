use anyhow::{Result, ensure};
use shoal_protocol::threads::{Thread, ThreadNumber};

use super::holds::{self, Keeper};
use super::{lifetime, records};
use crate::{Coordination, daemon::Daemon, scope::Caller};

impl Coordination {
    /// Keep the thread `number`, which `caller` reads, whatever its
    /// holders, with `reason`, until `caller`'s party releases it: the
    /// thread as the hold leaves it.
    pub async fn hold_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        reason: Option<String>,
    ) -> Result<Thread> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        let (id, keeper) = (thread.id, Keeper::party(&caller.space_id));
        (self.store)
            .write(move |tx| {
                holds::place(tx, id, keeper, reason);
                records::reread(tx, id)
            })
            .await
    }

    /// Release the hold of `caller`'s party on the thread `number`, which
    /// it reads: the thread as the release leaves it, or none once nothing
    /// keeps it and it goes.
    pub async fn release_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
    ) -> Result<Option<Thread>> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        let (id, keeper) = (thread.id, Keeper::party(&caller.space_id));
        let selector = thread.number.thread();
        (self.store)
            .write(move |tx| {
                ensure!(
                    holds::release(tx, id, &keeper),
                    "{selector} has no hold of yours to release; `shoal view {selector}` lists \
                     its holds"
                );
                if lifetime::ends(&tx.state(), id, None) {
                    records::delete(tx, &[id])?;
                    return Ok(None);
                }
                records::reread(tx, id).map(Some)
            })
            .await
    }
}

#[cfg(test)]
mod tests;
