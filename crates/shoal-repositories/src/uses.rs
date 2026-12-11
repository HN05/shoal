//! What other subsystems record of a repository's use, which decides
//! whether it may go or move.
use shoal_store::Read;
use std::collections::BTreeMap;

use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::state::WorkspaceState;

use crate::daemon::Records;

/// Whether anything recorded still uses the repository `id`: a queued agent
/// or job, a space, a kept branch, an unexpired checkpoint, removal record
/// or removed space's files, a pending issue proposal, a job waiting to
/// rerun, or a resource another repository's workspace borrows.
pub(crate) fn in_use(db: &Read<'_>, records: &dyn Records, id: &RepositoryId) -> Result<bool> {
    Ok(records.queue().queues_in(db.state(), id)?
        || records.spaces().spaces_kept(db, id)?
        || records.approvals().requests_in(db.state(), id)?
        || records.jobs().reruns_in(db.state(), id)
        || records.leases().borrowed(db, id)?)
}

/// What other subsystems record of a repository's use, which decides
/// whether its directory may move.
pub(crate) struct Activity {
    /// A lease handed its checkout to a caller.
    pub(crate) checkout_leased: bool,
    /// A chat runs in it.
    pub(crate) chats: bool,
    /// An agent launch, or a CI job other than one waiting for the runner,
    /// is queued for it.
    pub(crate) launches: bool,
    /// The state of each of its workspaces.
    pub(crate) workspace_states: BTreeMap<SpaceId, WorkspaceState>,
}

/// The [`Activity`] other subsystems record of the repository `id`.
pub(crate) fn activity(
    db: &Read<'_>,
    records: &dyn Records,
    id: &RepositoryId,
) -> Result<Activity> {
    Ok(Activity {
        checkout_leased: records.leases().checkout_leased(db, id)?,
        chats: records.spaces().chats_in(db, id)?,
        // Claiming a waiting job creates its workspace under the Git gate a
        // move holds.
        launches: records.queue().queues_work_in(db.state(), id)?,
        workspace_states: records.spaces().workspace_states(db, id)?,
    })
}
