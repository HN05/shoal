//! The leases a space holds that keep it from cleanup.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::containers::ContainerState;
use shoal_protocol::space_state::HeldLeases;
use shoal_store::among::Among;

/// The leases each space `among` covers holds that keep it, of those that
/// hold any. A simulator keeps the space while it leases it, and containers
/// while they may run.
pub fn held_among(db: &Connection, among: &Among) -> Result<HashMap<SpaceId, HeldLeases>> {
    let mut held: HashMap<SpaceId, HeldLeases> = HashMap::new();
    for space in holders(db, "resource_leases", among)? {
        held.entry(space).or_default().permits = true;
    }
    for space in holders(db, "simulators", among)? {
        held.entry(space).or_default().simulators = true;
    }
    for (space, state) in container_states(db, among)? {
        held.entry(space).or_default().containers |= state.active();
    }
    Ok(held)
}

/// The spaces `among` covers that lease a row of `table`.
fn holders(db: &Connection, table: &str, among: &Among) -> Result<HashSet<SpaceId>> {
    let sql = format!(
        "SELECT workspace_id FROM {table} WHERE {}",
        Among::condition("workspace_id")
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_map([among], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The state of the Compose project of each space `among` covers that
/// records one.
fn container_states(db: &Connection, among: &Among) -> Result<Vec<(SpaceId, ContainerState)>> {
    let sql = format!(
        "SELECT workspace_id,state FROM container_projects WHERE {}",
        Among::condition("workspace_id")
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_map([among], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
