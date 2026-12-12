//! The agents of a space whose hand-over this machine won from the hub's
//! pool, which start in the slot the claim held, as
//! `docs/design/queue.md#pooled-starts` says.
use anyhow::Result;
use rusqlite::params;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::Read;

use super::setup_waits::won_start;
use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use crate::state::{QueueKind, QueueState};

impl Agents {
    /// Start each waiting launch and restore of `space`, whose hand-over
    /// this machine won from the hub's pool, at once in the slot its claim
    /// holds, after admission made room for that slot. While the queue
    /// holds admission, as on a paused machine, they wait as any other, and
    /// so does one that cannot start.
    pub async fn start_won(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        let _gate = self.claim_admission().await?;
        let won = won_start(&self.store.state(), &*self.records, space);
        if !won || self.agent_queue.holds_admission() {
            return Ok(());
        }
        if let Err(error) = self.admit_waiting(daemon, None).await {
            log!("admission before the won hand-over of {space} failed: {error:#}");
        }
        let id = space.clone();
        let waiting = (self.store).read(move |db| waiting_agents(db, &id)).await?;
        // A restore that runs the agent itself holds its entry meanwhile.
        let held = self.agent_queue.held();
        for entry in waiting.into_iter().filter(|entry| !held.contains(entry)) {
            if let Err(error) = self.start_waiting_now(daemon, &entry).await {
                log!("{entry} of {space} did not start in its won slot: {error:#}");
            }
        }
        Ok(())
    }
}

/// The launches and restores of `space` that wait in the queue and that
/// nothing blocks.
fn waiting_agents(db: &Read<'_>, space: &SpaceId) -> Result<Vec<QueueEntryId>> {
    let waiting = db
        .prepare("SELECT id FROM agent_queue WHERE space_id=?1 AND state=?2 AND kind IN (?3,?4)")?
        .query_map(
            params![
                space,
                QueueState::Queued,
                QueueKind::Launch,
                QueueKind::Restore
            ],
            |row| row.get(0),
        )?
        .collect::<rusqlite::Result<Vec<QueueEntryId>>>()?;
    Ok((waiting.into_iter())
        .filter(|id| !super::blockers::records::blocked(db.state(), id))
        .collect())
}
