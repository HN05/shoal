use anyhow::Result;

use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use crate::Agents;
use crate::execution::recovery::SavedKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PooledStart {
    Queued,
    Started,
    Unqueued,
}

impl Agents {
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
    let executions = shoal_store::executions(state, space)?;
    let running = executions.iter().any(|execution| execution.agent.is_some());
    Ok(Some(match running || agent_saved(state, space) {
        true => PooledStart::Started,
        false => PooledStart::Unqueued,
    }))
}

fn agent_saved(state: &State, space: &SpaceId) -> bool {
    let saved = crate::saved_agents::rows::of_space(state, space);
    (saved.iter()).any(|entry| entry.kind() != SavedKind::Command)
        || !crate::saved_agents::sessions::of_space(state, space).is_empty()
}
