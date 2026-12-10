//! What the directory tells of a space taken over: the machine that has
//! the space, with the package the hub keeps of it.
use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::State;

use super::records::holder;
use crate::time::UnixTime;

/// The machine that has the space `id` and when it built the package the
/// hub keeps of it, if it sent one. A machine that reported the space
/// moved away has none to take over.
pub(crate) fn owners_package(state: &State, id: &SpaceId) -> Result<Option<(MemberId, UnixTime)>> {
    let Some(owner) = holder(state, id) else {
        return Ok(None);
    };
    let built_at = crate::packages::built_at_of(state, id, &owner)?;
    Ok(built_at.map(|built_at| (owner, built_at)))
}
