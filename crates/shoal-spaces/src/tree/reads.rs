use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;
use shoal_store::parent_records::{self, links};
use shoal_store::tree::{
    OwnAgents, TrackedAgents, above, below, has_own_agent, runs_agent, space_ref_of, space_refs,
};

use crate::model::SpaceRef;
use shoal_store::Read;

pub fn agent_runs(db: &Connection, id: &SpaceId, agents: &TrackedAgents) -> Result<bool> {
    shoal_store::exists(
        db,
        &format!("SELECT 1 WHERE {}", runs_agent("?1")),
        params![id, agents.parameter()],
    )
}

pub fn has_own(db: &Connection, id: &SpaceId, own: &OwnAgents) -> Result<bool> {
    shoal_store::exists(
        db,
        &format!("SELECT 1 WHERE {}", has_own_agent("?1")),
        params![id, own.parameter()],
    )
}

pub use shoal_store::parent_records::parent_id;

pub fn parent_ids(state: &State) -> HashMap<SpaceId, SpaceId> {
    (links(state))
        .map(|link| (link.space_id.clone(), link.parent_id.clone()))
        .collect()
}

pub fn below_elsewhere(db: &Read<'_>) -> Result<Vec<(SpaceId, SpaceId)>> {
    let mut elsewhere = Vec::new();
    for link in links(db.state()) {
        if !crate::spaces::records::exists(db.state(), &link.parent_id) {
            elsewhere.push((link.space_id.clone(), link.parent_id.clone()));
        }
    }
    Ok(elsewhere)
}

pub fn delegated_elsewhere(
    db: &Read<'_>,
    own: &OwnAgents,
) -> Result<Vec<(SpaceId, Vec<SpaceRef>)>> {
    let mut groups = Vec::new();
    for (space, above) in below_elsewhere(db)? {
        if own.has(&space) {
            continue;
        }
        let Some(first) = space_ref_of(db.state(), &space) else {
            continue;
        };
        let spaces = [first].into_iter().chain(delegated(db, &space, own)?);
        groups.push((above, spaces.collect()));
    }
    Ok(groups)
}

pub fn children(db: &Read<'_>, id: &SpaceId) -> Result<Vec<SpaceRef>> {
    let ids = shoal_store::tree::children(db.state(), id);
    let refs = space_refs(db.state(), &ids);
    Ok(super::by_name(refs.into_values().collect()))
}

pub fn parent(db: &Read<'_>, id: &SpaceId) -> Result<Option<SpaceRef>> {
    Ok(parent_records::link(db.state(), id)
        .and_then(|link| space_ref_of(db.state(), &link.parent_id)))
}

pub fn delegated(db: &Read<'_>, id: &SpaceId, own: &OwnAgents) -> Result<Vec<SpaceRef>> {
    let paths = below(db.state(), id, |space| !own.has(space));
    let depths: HashMap<SpaceId, usize> = (paths.into_iter())
        .filter_map(|mut path| Some((path.pop()?, path.len())))
        .filter(|(_, depth)| *depth > 0)
        .collect();
    let ids: Vec<SpaceId> = depths.keys().cloned().collect();
    let refs = space_refs(db.state(), &ids);
    let mut delegated: Vec<(usize, SpaceRef)> = (refs.into_values())
        .map(|space| (depths[&space.id], space))
        .collect();
    delegated.sort_by(|(a_depth, a), (b_depth, b)| (a_depth, &a.name).cmp(&(b_depth, &b.name)));
    Ok(delegated.into_iter().map(|(_, space)| space).collect())
}

pub fn receiving_paths(db: &Read<'_>, id: &SpaceId, own: &OwnAgents) -> Result<Vec<Vec<SpaceId>>> {
    let receivers = receiving_ancestors(db.state(), id, own);
    Ok((below(db.state(), id, |space| !own.has(space)).into_iter())
        .map(|path| receivers.iter().cloned().chain(path).collect())
        .collect())
}

fn receiving_ancestors(state: &State, id: &SpaceId, own: &OwnAgents) -> Vec<SpaceId> {
    let line = std::iter::once(id)
        .chain(&above(state, id))
        .cloned()
        .collect::<Vec<_>>();
    let mut receivers: Vec<SpaceId> = (line.windows(2))
        .take_while(|pair| !own.has(&pair[0]))
        .map(|pair| pair[1].clone())
        .collect();
    receivers.reverse();
    receivers
}

pub fn removal_depth(state: &State, id: &SpaceId) -> u32 {
    u32::try_from(above(state, id).len()).unwrap_or(u32::MAX)
}
