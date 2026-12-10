//! Who acts for a space from above: whether it has an agent of its own,
//! which passes its events up, and the spaces that decide its requests.
use anyhow::Result;
use rusqlite::params;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Read;
use shoal_store::tree::{self, TrackedAgents};

/// Whether the space `id` has an agent among `agents`.
pub fn has_running_agent(db: &Read<'_>, id: &SpaceId, agents: &TrackedAgents) -> Result<bool> {
    let agents = agents.with_reporting(db.state());
    shoal_store::exists(
        db,
        &format!("SELECT 1 WHERE {}", tree::has_agent("?1")),
        params![id, agents.parameter()],
    )
}

/// The parties that may decide the requests of the space `id`, nearest
/// first, as [`parties_above`] lists them. A space without an agent of its
/// own has its coordinator act there, so the parties above that coordinator
/// decide what it requests.
pub fn deciders(
    db: &Read<'_>,
    id: &SpaceId,
    agents: &TrackedAgents,
    elsewhere: Vec<SpaceId>,
) -> Result<Vec<SpaceId>> {
    let mut parties = parties_above(db, id, agents, elsewhere)?;
    if !has_running_agent(db, id, agents)? && parties.len() > 1 {
        parties.remove(0);
    }
    Ok(parties)
}

/// The parties above the space `id` that may decide what it passes up,
/// nearest first: the spaces above it with an agent here, then
/// `elsewhere`, those on the machines above, then space 0, which ends every
/// walk up.
pub fn parties_above(
    db: &Read<'_>,
    id: &SpaceId,
    agents: &TrackedAgents,
    elsewhere: Vec<SpaceId>,
) -> Result<Vec<SpaceId>> {
    let mut parties = tree::spaces_above(db, id, agents)?;
    parties.extend(elsewhere);
    parties.push(SpaceId::root());
    Ok(parties)
}

/// The parties from the space `id` up that may decide what passes up
/// through it, nearest first: `id` itself while it has an agent, then the
/// parties [`parties_above`] it lists.
pub fn parties_from(
    db: &Read<'_>,
    id: &SpaceId,
    agents: &TrackedAgents,
    elsewhere: Vec<SpaceId>,
) -> Result<Vec<SpaceId>> {
    let mut parties = parties_above(db, id, agents, elsewhere)?;
    if has_running_agent(db, id, agents)? {
        parties.insert(0, id.clone());
    }
    Ok(parties)
}

#[cfg(test)]
mod tests;
