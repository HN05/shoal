use anyhow::Result;
use rusqlite::params;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Read;
use shoal_store::tree::{self, TrackedAgents};

pub fn has_running_agent(db: &Read<'_>, id: &SpaceId, agents: &TrackedAgents) -> Result<bool> {
    let agents = agents.with_reporting(db.state());
    shoal_store::exists(
        db,
        &format!("SELECT 1 WHERE {}", tree::has_agent("?1")),
        params![id, agents.parameter()],
    )
}

/// The parties that decide what a space requests, nearest first, and the
/// party that acts for it, which decides none of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Deciders {
    pub acting: Option<SpaceId>,
    pub parties: Vec<SpaceId>,
}

/// A space without an agent of its own has its coordinator act there, so the
/// parties above that coordinator decide what it requests.
pub fn deciders(
    db: &Read<'_>,
    id: &SpaceId,
    agents: &TrackedAgents,
    elsewhere: Vec<SpaceId>,
) -> Result<Deciders> {
    let mut parties = parties_above(db, id, agents, elsewhere)?;
    let acting = match !has_running_agent(db, id, agents)? && parties.len() > 1 {
        true => Some(parties.remove(0)),
        false => None,
    };
    Ok(Deciders { acting, parties })
}

/// Space 0 ends every walk up.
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
