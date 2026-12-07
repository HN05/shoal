//! What the directory tells of a space taken over: the machine it lists
//! the space under, with the package the hub keeps of it.
use anyhow::Result;
use shoal_store::Read;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};

use super::owner;
use crate::time::UnixTime;

/// The machine the directory lists the space `id` under and when it built
/// the package the hub keeps of it, if it sent one.
pub(crate) fn owners_package(
    read: &Read<'_>,
    id: &SpaceId,
) -> Result<Option<(MemberId, UnixTime)>> {
    let Some(owner) = owner(read, id)? else {
        return Ok(None);
    };
    let built_at = crate::packages::built_at_of(read.state(), id, &owner)?;
    Ok(built_at.map(|built_at| (owner, built_at)))
}
