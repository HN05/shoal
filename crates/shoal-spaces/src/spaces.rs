//! Workspaces and chats share one namespace of IDs, so a request that names
//! a space acts on whichever kind it names.
use crate::model::RepositoryPart;
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_store::Read;

use crate::daemon::Records;
use crate::model::Space;

pub fn space_name(db: &rusqlite::Connection, id: &SpaceId) -> Result<Option<SpaceName>> {
    shoal_store::space_records::name_of(db, id)
}

pub fn space_ids(db: &rusqlite::Connection) -> Result<std::collections::HashSet<SpaceId>> {
    Ok(db
        .prepare("SELECT id FROM spaces")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Fills in what every space keeps beside its row: its holds, ready marks,
/// progress, parent, children and the worktrees it reads.
pub fn load_shared<P: RepositoryPart>(db: &Read<'_>, space: &mut Space<P>) -> Result<()> {
    space.holds = crate::holds::list(db.state(), &space.id);
    space.review = crate::ready_marks::list(db.state(), &space.id)?;
    space.progress = crate::progress::current(db.state(), &space.id);
    space.parent = crate::tree::parent(db, &space.id)?;
    space.children = crate::tree::children(db, &space.id)?;
    space.accesses = crate::accesses::records::of(db, &space.id)?;
    Ok(())
}

/// Fills in what other subsystems keep of every space, through `records`:
/// its agent's state, sleep, wake, restart and place in the queue, and its
/// links.
pub fn load_recorded<P: RepositoryPart>(
    db: &Read<'_>,
    records: &dyn Records,
    space: &mut Space<P>,
) -> Result<()> {
    let agent = records.turns().agent_record(db, &space.id)?;
    space.agent_state = agent.state;
    space.sleep = agent.sleep;
    space.wake_at = agent.wake_at;
    space.asleep = agent.asleep;
    space.restart = agent.restart;
    space.links = records.links().space_links(db.state(), &space.id)?;
    Ok(())
}

/// Derives each one's state from a snapshot of its records, read through
/// `records` once for all of them.
pub fn load_states<P: RepositoryPart>(
    db: &Read<'_>,
    records: &dyn Records,
    spaces: &mut [Space<P>],
) -> Result<()> {
    let ids: Vec<SpaceId> = spaces.iter().map(|space| space.id.clone()).collect();
    let mut states = snapshot::states(db, records, &ids, snapshot::Decoding::Shown)?;
    for space in spaces {
        if let Some(state) = states.remove(&space.id) {
            space.space_state = state;
        }
    }
    Ok(())
}

/// Of every workspace when `repository` is `None`.
pub fn workspace_ids(
    db: &rusqlite::Connection,
    repository: Option<&RepositoryId>,
) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare(
            "SELECT id FROM spaces JOIN workspaces USING(id)
                WHERE ?1 IS NULL OR repository_id=?1",
        )?
        .query_map([repository], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

mod directories;
pub mod done;
pub mod environment;
pub mod export;
pub use export::{HELD_FOR_READER, MovePacking};
mod find;
mod hooks;
pub mod location;
pub mod naming;
pub mod offers;
pub mod pooled;
pub mod priority;
pub(crate) mod record;
pub mod records;
pub mod removal_notices;
pub mod scopes;
pub mod selection;
pub use selection::selected;
mod agent_sessions;
pub mod following;
pub mod sessions;
pub mod snapshot;
pub mod status;
mod targets;
