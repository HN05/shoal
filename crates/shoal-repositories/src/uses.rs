use shoal_store::State;
use std::collections::BTreeMap;

use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::state::WorkspaceState;

use crate::daemon::Records;

pub(crate) fn in_use(state: &State, records: &dyn Records, id: &RepositoryId) -> Result<bool> {
    Ok(records.queue().queues_in(state, id)
        || records.spaces().spaces_kept(state, id)
        || records.approvals().requests_in(state, id)?
        || records.jobs().reruns_in(state, id)
        || records.leases().borrowed(state, id))
}

pub(crate) struct Activity {
    pub(crate) checkout_leased: bool,
    pub(crate) chats: bool,
    pub(crate) launches: bool,
    pub(crate) workspace_states: BTreeMap<SpaceId, WorkspaceState>,
}

pub(crate) fn activity(state: &State, records: &dyn Records, id: &RepositoryId) -> Activity {
    Activity {
        checkout_leased: records.leases().checkout_leased(state, id),
        chats: records.spaces().chats_in(state, id),
        // Claiming a waiting job creates its workspace under the Git gate a
        // move holds.
        launches: records.queue().queues_work_in(state, id),
        workspace_states: records.spaces().workspace_states(state, id),
    }
}
