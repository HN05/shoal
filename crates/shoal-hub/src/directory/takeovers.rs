//! What the directory tells of a space taken over: the machine it lists
//! the space under, with the package the hub keeps of it.
use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::State;

use super::owner;
use crate::time::UnixTime;

/// The machine the directory lists the space `id` under and when it built
/// the package the hub keeps of it, if it sent one.
pub(crate) fn owners_package(state: &State, id: &SpaceId) -> Result<Option<(MemberId, UnixTime)>> {
    let Some(owner) = owner(state, id) else {
        return Ok(None);
    };
    let built_at = crate::packages::built_at_of(state, id, &owner)?;
    Ok(built_at.map(|built_at| (owner, built_at)))
}
