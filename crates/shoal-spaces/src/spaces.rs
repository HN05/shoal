//! Workspaces and chats share one namespace of IDs, so a request that names
//! a space acts on whichever kind it names.
use crate::model::RepositoryPart;
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_store::{Read, State};

use crate::daemon::Records;
use crate::model::Space;

pub fn space_name(state: &State, id: &SpaceId) -> Option<SpaceName> {
    shoal_store::space_records::name_of(state, id)
}

/// Fills in what every space keeps beside its row: its holds, ready marks,
/// progress, parent, children and the worktrees it reads.
pub fn load_shared<P: RepositoryPart>(db: &Read<'_>, space: &mut Space<P>) -> Result<()> {
    space.holds = crate::holds::list(db.state(), &space.id);
    space.review = crate::ready_marks::list(db.state(), &space.id)?;
    space.progress = crate::progress::current(db.state(), &space.id);
    space.parent = crate::tree::parent(db, &space.id)?;
    space.children = crate::tree::children(db, &space.id)?;
    space.accesses = crate::accesses::records::of(db.state(), &space.id);
    Ok(())
}

/// Fills in what other subsystems keep of every space, through `records`:
/// its agent's state, sleep, wake, restart and place in the queue, and its
/// links.
pub fn load_recorded<P: RepositoryPart>(
    state: &State,
    records: &dyn Records,
    space: &mut Space<P>,
) -> Result<()> {
    let launch = records.queue().launch_waits(state, &space.id);
    crate::progress::editing::include_launch(&mut space.progress, &launch, space.started_at);
    let agent = records.turns().agent_record(state, &space.id)?;
    space.agent_state = agent.state;
    space.sleep = agent.sleep;
    space.wake_at = agent.wake_at;
    space.asleep = agent.asleep;
    space.restart = agent.restart;
    space.links = records.links().space_links(state, &space.id)?;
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
    let mut states = snapshot::states(db, records, &ids)?;
    for space in spaces {
        if let Some(state) = states.remove(&space.id) {
            space.space_state = state;
        }
    }
    Ok(())
}

/// Of every workspace when `repository` is `None`.
pub fn workspace_ids(state: &State, repository: Option<&RepositoryId>) -> Vec<SpaceId> {
    let workspaces = match repository {
        Some(repository) => shoal_store::spaces::workspace_rows_of(state, repository),
        None => shoal_store::spaces::workspace_rows(state).collect(),
    };
    (workspaces.into_iter())
        .filter_map(|workspace| Some(shoal_store::spaces::worker(state, workspace)?.id.clone()))
        .collect()
}

mod directories;
pub mod done;
pub mod environment;
pub mod export;
pub use export::{HELD_FOR_READER, MovePacking};
mod editing;
mod find;
mod hooks;
pub mod location;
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
