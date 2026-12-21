//! Restores that the place where an agent ran carries out, once a terminal
//! restored that place after the agent's wrapper ended and resumed Shoal
//! there. The agent queue still decides when the agent starts.
//! [`docs/design/terminals.md`](../../../../docs/design/terminals.md#restored-blocks)
//! says when a terminal restores a place.
mod decide;

use std::time::{Duration, Instant};

use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::queue::restore_here::RestoreHere;
use shoal_protocol::sessions::Origin;

use shoal_ids::queue_entry_ids::QueueEntryId;

use super::Grant;
use crate::Agents;
use crate::daemon::Daemon;
use crate::state::QueueKind;
use decide::{Decision, Recorded};

/// How long the daemon holds a restore for the place a terminal restores,
/// whose Shoal process links within seconds where the terminal resumes it.
/// The sweep that runs admission at least every 15 seconds ends the hold.
const PLACE_WAIT: Duration = Duration::from_secs(30);

impl Agents {
    /// Return the starting restore `id` to the queue, held until the place
    /// its agent ran in, which a terminal restores now, links to carry it
    /// out, or for [`PLACE_WAIT`].
    pub async fn await_restored_place(&self, id: &QueueEntryId) -> Result<()> {
        // Under the gate, no pass admits the entry before it holds.
        let _gate = self.claim_admission().await?;
        let owned = id.clone();
        (self.store)
            .write(move |tx| {
                let state = tx.state();
                let entry = shoal_store::agent_queue::get(&state, &owned);
                let restore = entry.is_some_and(|entry| entry.kind() == QueueKind::Restore);
                anyhow::ensure!(restore, "queue entry {owned} is no restore");
                super::store::return_start(tx, &owned);
                Ok(())
            })
            .await?;
        self.agent_queue
            .await_place(id, Instant::now() + PLACE_WAIT);
        Ok(())
    }

    /// The space whose agent ran as `execution`, while it saved something.
    pub fn restored_space(&self, execution: &ExecutionId) -> Option<SpaceId> {
        crate::saved_agents::rows::of_execution(&self.store.state(), execution)
            .map(|(space, _)| space)
    }

    /// Carry out, in `place`, the queued restore of the agent that ran there
    /// as `execution`. Answers once admission starts the restore, which the
    /// caller then runs, or with why the place restores no agent.
    pub async fn restore_here(
        &self,
        daemon: &dyn Daemon,
        execution: &ExecutionId,
        place: &Origin,
    ) -> Result<RestoreHere> {
        // Under the gate, no pass admits the restore for the daemon to start
        // before the link holds it.
        let gate = self.claim_admission().await?;
        let (space, entry) = match self.decide_restore_here(execution, place) {
            Decision::Answer(answer) => return Ok(answer),
            Decision::Carry { space, entry } => (space, entry),
        };
        let link = self.agent_queue.link_place_restore(execution);
        drop(gate);
        let grant = match self.admit_agent_restore(daemon, &link, &space).await {
            Ok(grant) => grant,
            // A stop, a completion or the space's removal took the restore.
            Err(error) => match self.decide_restore_here(execution, place) {
                Decision::Answer(answer) => return Ok(answer),
                Decision::Carry { .. } => return Err(error),
            },
        };
        if let Grant::Recovery(epoch) = grant {
            self.agent_queue.admit_on_recovery(&entry, epoch);
        }
        Ok(RestoreHere::Admitted { space, entry })
    }

    fn decide_restore_here(&self, execution: &ExecutionId, place: &Origin) -> Decision {
        let state = self.store.state();
        decide::restore_here(&Recorded::read(&state, execution), place)
    }
}
