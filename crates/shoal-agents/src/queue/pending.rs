use anyhow::Result;
use shoal_store::State;

use crate::Agents;
use crate::daemon::Daemon;

impl Agents {
    /// Read before the pass claims the queue's gate, so a pass with nothing to
    /// do writes nothing. What adds work after this read wakes the queue again:
    /// a write to the store, or the queue's own wake.
    pub(crate) async fn dispatch_pending(&self, daemon: &dyn Daemon) -> Result<bool> {
        // A pause, its reclaim's included, ends once it lasts too long.
        let queue = &self.agent_queue;
        if !queue.waiting_oneshots().is_empty() || queue.any_paused() || queue.controls_jobs() {
            return Ok(true);
        }
        Ok(stored_work(&self.store.state(), &*self.records)?
            || !daemon.pool().pooled_offers().await?.is_empty())
    }
}

/// The pass may find a restart's new wrapper's entry gone.
fn stored_work(state: &State, records: &dyn crate::daemon::Records) -> Result<bool> {
    let renewals = crate::restarts::record::renewals(state)?;
    Ok(!shoal_store::agent_queue::all(state).is_empty()
        || super::stopped::restore_requested(state, records)
        || renewals.iter().any(|renewal| renewal.entry.is_some()))
}

#[cfg(test)]
mod tests;
