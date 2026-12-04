//! What the directory tells of a space taken over: the machine it lists
//! the space under with the package the hub keeps of it, and whether a
//! machine claimed it.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};

use super::owner;
use crate::time::UnixTime;

/// The machine the directory lists the space `id` under and when it built
/// the package the hub keeps of it, if it sent one.
pub(crate) fn owners_package(
    tx: &Connection,
    id: &SpaceId,
) -> Result<Option<(MemberId, UnixTime)>> {
    let Some(owner) = owner(tx, id)? else {
        return Ok(None);
    };
    let built_at = crate::packages::built_at_of(tx, id, &owner)?;
    Ok(built_at.map(|built_at| (owner, built_at)))
}

/// Whether `member` claimed the space `id`, or the directory lists the
/// space under it once its claim's import reported it.
pub(crate) fn taken_by(tx: &Connection, id: &SpaceId, member: &MemberId) -> Result<bool> {
    Ok(owner(tx, id)?.as_ref() == Some(member) || super::records::claimed_by(tx, id, member)?)
}
