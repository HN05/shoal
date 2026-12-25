//! The agents of a space whose hand-over this machine won from the hub's
//! pool, which start in the slot the claim held, as
//! `docs/design/queue.md#pooled-starts` says.
use anyhow::Result;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::State;

use super::setup_waits::won_start;
use super::store::record;
use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use crate::state::{QueueKind, QueueState};

impl Agents {
    /// Admit the waiting launches and restores of `space`, whose hand-over
    /// this machine won from the hub's pool, into the slot its claim holds,
    /// as far as admission's holds allow. Returns whether none still waits.
    pub async fn start_won(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<bool> {
        let _gate = self.claim_admission().await?;
        let won = won_start(&self.store.state(), &*self.records, space).is_some();
        if won
            && !self.agent_queue.holds_admission()
            && let Err(error) = self.admit_waiting(daemon, None).await
        {
            log!("admission of the won hand-over of {space} failed: {error:#}");
        }
        Ok(waiting_agents(&self.store.state(), space).is_empty())
    }
}

/// The launches and restores of `space` that wait in the queue and that
/// nothing blocks.
fn waiting_agents(state: &State, space: &SpaceId) -> Vec<QueueEntryId> {
    let waiting = (record::of_space(state, space).into_iter()).filter(|entry| {
        matches!(entry.kind(), QueueKind::Launch | QueueKind::Restore)
            && entry.state() == QueueState::Queued
            && !super::blockers::records::blocked(state, entry.id())
    });
    super::store::ids(waiting)
}
