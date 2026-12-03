//! Which machine each space was taken over from, out of the package the
//! hub keeps of it while that machine is offline.
use anyhow::{Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension as _, params};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::Write;

use super::owner;
use crate::{members, time::UnixTime};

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

/// What tells the machines that count as connected: those with a link the
/// daemon run `run` registered, and the hub's `own`.
#[derive(Clone, Copy)]
pub(crate) struct Connected<'a> {
    pub run: &'a str,
    pub own: &'a MemberId,
}

impl Connected<'_> {
    /// Whether `member` counts as connected, as the store records its link.
    fn holds(&self, tx: &Connection, member: &MemberId) -> Result<bool> {
        Ok(member == self.own || members::links::is_open(tx, member, self.run)?)
    }
}

/// Record that `claimer`'s claim of the space `id` takes it over from the
/// hub's package. Refused unless the machine the directory lists it under
/// is another than `claimer` and not `connected`, or it `handed` the space
/// over to `claimer`. A link that opens records itself before it retires
/// the spaces taken over, so either this sees it or it sees this.
pub(crate) fn record_takeover(
    tx: &Write<'_>,
    id: &SpaceId,
    claimer: &MemberId,
    (connected, handed): (Connected<'_>, bool),
) -> Result<()> {
    let Some((owner, _)) = owners_package(tx, id)? else {
        bail!("the hub keeps no package of space {id} to take it over from");
    };
    ensure!(&owner != claimer, "space {id} is already this machine's");
    if !handed && connected.holds(tx, &owner)? {
        let space = super::shown(tx, id)?;
        bail!(
            "the machine of space {space} is connected again, so the space stays there; shoal move {space} --machine moves it"
        );
    }
    tx.execute(
        "INSERT INTO hub_takeovers(space_id, member_id) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET member_id=excluded.member_id",
        params![id, owner],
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
