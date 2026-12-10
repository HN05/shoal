//! The agents that hold leases, and which of them sleep, as leases read them.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::params;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Read;

use crate::Agents;
use crate::state::{QueueKind, QueueState};
use crate::time::UnixTime;

impl Agents {
    /// The spaces whose agent has not ended for good: one recorded as
    /// running or whose wrapper waits to restore it, one whose restore
    /// waits in the agent queue or starts, and one a restart starts in a
    /// new wrapper.
    pub async fn agent_spaces(&self) -> Result<HashSet<SpaceId>> {
        (self.store)
            .read(|db| {
                let mut spaces = crate::restarts::record::renewing_spaces(db.state())?;
                spaces.extend(recorded_agent_spaces(db)?);
                Ok(spaces)
            })
            .await
    }

    /// The spaces whose agent is asleep, each with when its harness
    /// stopped: none of its processes runs and its restore waits in the
    /// agent queue, which it entered as the agent stopped and leaves once
    /// it runs again, whatever wakes it meanwhile.
    pub async fn asleep_agents(&self) -> Result<HashMap<SpaceId, UnixTime>> {
        self.store.read(asleep_agents).await
    }
}

/// [`Agents::asleep_agents`] as the store records them.
fn asleep_agents(db: &Read<'_>) -> Result<HashMap<SpaceId, UnixTime>> {
    let running: HashSet<SpaceId> = (crate::executions::agent_executions(db.state())?.into_iter())
        .filter(|execution| execution.child.is_some() || execution.group_id.is_some())
        .map(|execution| execution.space_id)
        .collect();
    let restores: Vec<(SpaceId, UnixTime)> = db
        .prepare(
            "SELECT space_id,(SELECT record FROM queue_entries WHERE entry_id=agent_queue.id) AS record FROM agent_queue
             WHERE kind=?1 AND state=?2 AND space_id IS NOT NULL",
        )?
        .query_map(params![QueueKind::Restore, QueueState::Queued], |row| {
            Ok((
                row.get(0)?,
                crate::queue::store::record::of(row)?.created_at,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut asleep: HashMap<SpaceId, UnixTime> = HashMap::new();
    for (space, queued_at) in restores
        .into_iter()
        .filter(|(space, _)| !running.contains(space))
    {
        let first = asleep.entry(space).or_insert(queued_at);
        *first = (*first).min(queued_at);
    }
    Ok(asleep)
}

/// The spaces with an agent execution or a queued restore.
fn recorded_agent_spaces(db: &Read<'_>) -> Result<HashSet<SpaceId>> {
    let mut spaces: HashSet<SpaceId> = db
        .prepare("SELECT space_id FROM agent_queue WHERE kind=?1 AND space_id IS NOT NULL")?
        .query_map(params![QueueKind::Restore], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let agents = crate::executions::agent_executions(db.state())?.into_iter();
    spaces.extend(agents.map(|execution| execution.space_id));
    Ok(spaces)
}
