//! The handoffs of a space's work from one agent tool to another. The new
//! agent's first session report completes a handoff and journals it.
use crate::Write;
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::transcripts::HandedOverSession;

use crate::records::Json;

crate::stored_record! {
    /// A handoff, as its row keeps it.
    HandoffRecord(Sides) in agent_handoffs.record;
    samples = tests::samples();
}

/// The two sides of a handoff, as its record keeps them.
#[derive(Serialize, Deserialize, JsonSchema)]
struct Sides {
    from: HandedOverSession,
    to: HandedOverSession,
}

/// Delete the handoffs of the space `id`, once this machine keeps no
/// record of the space.
pub fn forget(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    tx.execute("DELETE FROM agent_handoffs WHERE space_id=?1", [id])?;
    Ok(())
}

/// Record that the agent `to` names takes the work of the space `space_id`
/// over from the session `from`. An earlier handoff of the space whose
/// agent never reported a session goes: nothing continues from it.
pub fn record(
    tx: &Write<'_>,
    space_id: &SpaceId,
    from: &HandedOverSession,
    to: &HandedOverSession,
) -> Result<()> {
    tx.execute(
        "DELETE FROM agent_handoffs WHERE space_id=?1 AND session IS NULL",
        [space_id],
    )?;
    let sides = Sides {
        from: from.clone(),
        to: to.clone(),
    };
    tx.execute(
        "INSERT INTO agent_handoffs(space_id,agent,record) VALUES (?1,?2,?3)",
        params![space_id, to.agent, Json::<HandoffRecord>::new(sides)],
    )?;
    Ok(())
}

/// Complete the handoff of the space `space_id` that waits for a session of
/// the agent `execution` runs, which reported `session`.
pub fn started(
    tx: &Write<'_>,
    space_id: &SpaceId,
    execution: &ExecutionId,
    session: &AgentSessionId,
) -> Result<()> {
    let Some(agent) = crate::find_execution(tx, execution)?.and_then(|run| run.agent) else {
        return Ok(());
    };
    tx.execute(
        "UPDATE agent_handoffs SET session=?3
         WHERE space_id=?1 AND session IS NULL AND agent=?2",
        params![space_id, agent, session],
    )?;
    Ok(())
}

/// The session each session a handoff of the space `space_id` started
/// took over from, by the session it started.
pub fn continued_from(
    db: &Connection,
    space_id: &SpaceId,
) -> Result<HashMap<AgentSessionId, HandedOverSession>> {
    let rows: Vec<(AgentSessionId, Json<HandoffRecord>)> = db
        .prepare(
            "SELECT session,record FROM agent_handoffs
             WHERE space_id=?1 AND session IS NOT NULL ORDER BY id",
        )?
        .query_map([space_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok((rows.into_iter())
        .map(|(session, record)| (session, record.into_inner().from))
        .collect())
}

#[cfg(test)]
mod tests;
