//! Where the pooled starts this machine claimed stand, which its claims
//! settle by; `docs/design/hub.md#the-pool` says why.
use anyhow::Result;

use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use crate::Agents;
use crate::execution::recovery::SavedKind;

/// Where the pooled start of a space stands on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PooledStart {
    /// Its launch waits in the queue, or for the space's preparation.
    Queued,
    /// Its agent started.
    Started,
    /// The space is here without its launch or an agent.
    Unqueued,
}

impl Agents {
    /// Where the pooled start of `space` stands here; none without the
    /// space.
    pub async fn pooled_start(&self, space: &SpaceId) -> Result<Option<PooledStart>> {
        pooled_start(&self.store.state(), space)
    }
}

fn pooled_start(state: &State, space: &SpaceId) -> Result<Option<PooledStart>> {
    if shoal_store::spaces::facts(state, space).is_none() {
        return Ok(None);
    }
    if super::store::queues_launch_in(state, space) {
        return Ok(Some(PooledStart::Queued));
    }
    // Its setup runs as an execution too, before any agent starts.
    let executions = shoal_store::executions(state, space)?;
    let running = executions.iter().any(|execution| execution.agent.is_some());
    Ok(Some(match running || agent_saved(state, space) {
        true => PooledStart::Started,
        false => PooledStart::Unqueued,
    }))
}

/// Whether an agent of `space` ran and a stop saved it, or it left its last
/// session, as once its execution went.
fn agent_saved(state: &State, space: &SpaceId) -> bool {
    let saved = crate::saved_agents::rows::of_space(state, space);
    (saved.iter()).any(|entry| entry.kind() != SavedKind::Command)
        || !crate::saved_agents::sessions::of_space(state, space).is_empty()
}
