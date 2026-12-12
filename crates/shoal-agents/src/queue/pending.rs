//! Whether the agent queue's pass has anything to settle or admit, read
//! before it claims the queue's gate, so a pass with nothing to do writes
//! nothing.
use anyhow::Result;
use shoal_store::Read;

use crate::Agents;
use crate::daemon::Daemon;

impl Agents {
    /// Whether a pass has work: an entry in the queue, a restore a stopped
    /// agent requested, a waiting one-shot run, a restart whose new wrapper
    /// starts from the queue, or a start the hub's pool offers. What adds
    /// work after this read wakes the queue again: a write to the store, or
    /// the queue's own wake.
    pub(crate) async fn dispatch_pending(&self, daemon: &dyn Daemon) -> Result<bool> {
        // A pause, its reclaim's included, ends once it lasts too long.
        let queue = &self.agent_queue;
        if !queue.waiting_oneshots().is_empty() || queue.any_paused() || queue.controls_jobs() {
            return Ok(true);
        }
        let records = self.records.clone();
        Ok(self
            .store
            .read(move |db| stored_work(db, &*records))
            .await?
            || !daemon.pool().pooled_offers().await?.is_empty())
    }
}

/// Whether the queue holds an entry, in any state, a stopped agent
/// requested a restore for the queue to record, or a restart's new wrapper
/// starts from an entry the pass may find gone.
fn stored_work(db: &Read<'_>, records: &dyn crate::daemon::Records) -> Result<bool> {
    let renewals = crate::restarts::record::renewals(db.state())?;
    Ok(!shoal_store::agent_queue::all(db.state()).is_empty()
        || super::stopped::restore_requested(db, records)?
        || renewals.iter().any(|renewal| renewal.entry.is_some()))
}

#[cfg(test)]
mod tests;
