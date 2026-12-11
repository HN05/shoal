//! The reads of the space tree, over the store's one walk up and one walk
//! down.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;
use shoal_store::among::Among;
use shoal_store::parent_records::{self, links};
use shoal_store::tree::{
    OwnAgents, TrackedAgents, above, below, has_agent, has_own_agent, runs_agent, space_ref_of,
    space_refs,
};

use crate::model::SpaceRef;
use shoal_store::Read;

/// In any turn state.
pub fn agent_runs(db: &Connection, id: &SpaceId, agents: &TrackedAgents) -> Result<bool> {
    shoal_store::exists(
        db,
        &format!("SELECT 1 WHERE {}", runs_agent("?1")),
        params![id, agents.parameter()],
    )
}

/// Whether the space `id` has an agent of its own among `own`.
pub fn has_own(db: &Connection, id: &SpaceId, own: &OwnAgents) -> Result<bool> {
    shoal_store::exists(
        db,
        &format!("SELECT 1 WHERE {}", has_own_agent("?1")),
        params![id, own.parameter()],
    )
}

/// None for a top-level space.
pub fn parent_id(state: &State, id: &SpaceId) -> Option<SpaceId> {
    parent_records::parent_id(state, id)
}

/// By the ID of the space below, which a top-level space is not. The parent
/// may run on another machine.
pub fn parent_ids(state: &State) -> HashMap<SpaceId, SpaceId> {
    (links(state))
        .map(|link| (link.space_id.clone(), link.parent_id.clone()))
        .collect()
}

/// Each with that parent, which runs on another machine.
pub fn below_elsewhere(db: &Read<'_>) -> Result<Vec<(SpaceId, SpaceId)>> {
    let mut elsewhere = Vec::new();
    for link in links(db.state()) {
        if !crate::spaces::records::exists(db, &link.parent_id)? {
            elsewhere.push((link.space_id.clone(), link.parent_id.clone()));
        }
    }
    Ok(elsewhere)
}

/// By the space above them there: each space without an agent of its own
/// whose parent runs elsewhere, then those below it whose activity it would
/// receive, as [`delegated`] walks them.
pub fn delegated_elsewhere(
    db: &Read<'_>,
    own: &OwnAgents,
) -> Result<Vec<(SpaceId, Vec<SpaceRef>)>> {
    let mut groups = Vec::new();
    for (space, above) in below_elsewhere(db)? {
        if own.has(&space) {
            continue;
        }
        let Some(first) = space_ref_of(db, &space)? else {
            continue;
        };
        let spaces = [first].into_iter().chain(delegated(db, &space, own)?);
        groups.push((above, spaces.collect()));
    }
    Ok(groups)
}

/// As [`has_agent`] counts one.
pub fn with_agents(db: &Read<'_>, agents: &TrackedAgents) -> Result<HashSet<SpaceId>> {
    let agents = agents.with_reporting(db.state());
    Ok(db
        .prepare(&format!(
            "SELECT id FROM spaces WHERE {}",
            has_agent("spaces.id")
        ))?
        .query_map(params![Option::<String>::None, agents.parameter()], |row| {
            row.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// A query of `columns` from the workspaces among those bound as `?1`, or
/// from every workspace when it is NULL.
pub fn workspaces_among_query(columns: &str) -> String {
    format!(
        "SELECT {columns} FROM spaces JOIN workspaces USING(id)
            WHERE ?1 IS NULL OR {}",
        Among::condition("id")
    )
}

/// By name.
pub fn children(db: &Read<'_>, id: &SpaceId) -> Result<Vec<SpaceRef>> {
    let ids: Vec<SpaceId> = (parent_records::children(db.state(), id))
        .map(|link| link.space_id.clone())
        .collect();
    let refs = space_refs(db, &Among::new(&ids))?;
    Ok(super::by_name(refs.into_values().collect()))
}

/// None for a top-level space.
pub fn parent(db: &Read<'_>, id: &SpaceId) -> Result<Option<SpaceRef>> {
    match parent_id(db.state(), id) {
        Some(parent) => space_ref_of(db, &parent),
        None => Ok(None),
    }
}

/// Nearest first, those at one depth by name.
pub fn delegated(db: &Read<'_>, id: &SpaceId, own: &OwnAgents) -> Result<Vec<SpaceRef>> {
    let paths = below(db.state(), id, |space| !own.has(space));
    let depths: HashMap<SpaceId, usize> = (paths.into_iter())
        .filter_map(|mut path| Some((path.pop()?, path.len())))
        .filter(|(_, depth)| *depth > 0)
        .collect();
    let refs = space_refs(db, &Among::new(depths.keys()))?;
    let mut delegated: Vec<(usize, SpaceRef)> = (refs.into_values())
        .map(|space| (depths[&space.id], space))
        .collect();
    delegated.sort_by(|(a_depth, a), (b_depth, b)| (a_depth, &a.name).cmp(&(b_depth, &b.name)));
    Ok(delegated.into_iter().map(|(_, space)| space).collect())
}

/// Each as the path of spaces down to it from the topmost space that
/// receives `id`'s own activity: `id` itself when it has an agent of its
/// own, otherwise the nearest ancestor that has one, or the root.
pub fn receiving_paths(state: &State, id: &SpaceId, own: &OwnAgents) -> Vec<Vec<SpaceId>> {
    let receivers = receiving_ancestors(state, id, own);
    (below(state, id, |space| !own.has(space)).into_iter())
        .map(|path| receivers.iter().cloned().chain(path).collect())
        .collect()
}

/// Topmost first: each parent while the space below it has no agent of its
/// own.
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

/// The longest chain of spaces whose removals take the space first, each
/// the next one's parent.
pub fn removal_depth(state: &State, id: &SpaceId) -> u32 {
    u32::try_from(above(state, id).len()).unwrap_or(u32::MAX)
}
