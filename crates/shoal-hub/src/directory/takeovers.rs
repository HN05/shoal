//! Which machine each space was taken over from, out of the package the
//! hub keeps of it while that machine is offline.
use std::collections::HashSet;

use anyhow::{Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension as _, params};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::Write;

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
    Ok(tx
        .query_row(
            "SELECT built_at FROM hub_packages WHERE space_id=?1 AND member_id=?2",
            params![id, owner],
            |row| row.get(0),
        )
        .optional()?
        .map(|built_at| (owner, built_at)))
}

/// Record that `claimer`'s claim of the space `id` takes it over from the
/// hub's package. Refused unless the machine the directory lists it under
/// is another than `claimer` and not among the `connected` ones, or it
/// `handed` the space over to `claimer`.
pub(crate) fn record_takeover(
    tx: &Write<'_>,
    id: &SpaceId,
    claimer: &MemberId,
    (connected, handed): (&HashSet<MemberId>, bool),
) -> Result<()> {
    let Some((owner, _)) = owners_package(tx, id)? else {
        bail!("the hub keeps no package of space {id} to take it over from");
    };
    ensure!(&owner != claimer, "space {id} is already this machine's");
    if !handed && connected.contains(&owner) {
        let space = super::shown(tx, id)?;
        bail!(
            "the machine of space {space} is connected again, so the space stays there; shoal move {space} --machine moves it"
        );
    }
    tx.execute(
        "INSERT INTO hub_takeovers(space_id, member_id, taken_at) VALUES (?1,?2,?3)
         ON CONFLICT(space_id) DO UPDATE SET member_id=excluded.member_id,
            taken_at=excluded.taken_at",
        params![id, owner, UnixTime::now()],
    )?;
    Ok(())
}

/// Whether another machine took the space `id` over from `member`, which
/// has yet to retire its copy.
pub(crate) fn taken_from(tx: &Connection, id: &SpaceId, member: &MemberId) -> Result<bool> {
    let taken = tx
        .query_row(
            "SELECT 1 FROM hub_takeovers WHERE space_id=?1 AND member_id=?2",
            params![id, member],
            |_| Ok(()),
        )
        .optional()?;
    Ok(taken.is_some())
}

/// Forget the takeovers of spaces taken from `member`, as once the hub
/// revoked it.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute("DELETE FROM hub_takeovers WHERE member_id=?1", [member])?;
    Ok(())
}
