//! The hub's one sequence of space numbers across its machines.
use anyhow::Result;
use rusqlite::Connection;
use rusqlite::{OptionalExtension as _, params};
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::hub::numbering::{Numbering, Renumbering, ReservedRenumbering, Revision};
use shoal_store::Write;
use shoal_store::records::Json;

use super::stored::ListingRecord;
use holders::Holders;

/// How many spare numbers the hub keeps for each machine.
const SPARES: usize = 3;

/// The numbers the hub keeps for `member`, its spares topped up to
/// [`SPARES`], in the answer of the revision `answered_in`.
pub(super) fn kept_for(
    tx: &Write<'_>,
    member: &MemberId,
    answered_in: Revision,
) -> Result<Numbering> {
    let mut spares = spares(tx, member)?;
    while spares.len() < SPARES {
        let number = Holders::read(tx)?.smallest_free();
        reserve(tx, member, None, number)?;
        spares.push(number);
    }
    spares.sort();
    Ok(Numbering {
        spares,
        renumbered: renumbered(tx, member)?,
        reserved: renumbered_reserved(tx, member)?,
        answered_in,
        repositories: Vec::new(),
    })
}

/// Settle the number of `member`'s space `id`, which the directory lists
/// under it now. A number the hub kept for the machine that the space took
/// becomes its listed number, which ends any renumbering. When another
/// machine's space or reservation held the number first, the hub keeps a
/// new one for the space, unless it keeps one already.
pub(super) fn settle(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    let number = listed_number(tx, id)?;
    if took_kept(tx, member, id, number)? {
        // As where the machine holds the space's new number without a
        // space and gives it a spare instead.
        return release(tx, member, id);
    }
    let holders = Holders::read(tx)?;
    if renumbering(tx, id)?.is_some() || !holders.held_elsewhere(member, id, number) {
        return Ok(());
    }
    reserve(tx, member, Some(id), holders.smallest_free())
}

/// Keep the number of the space `id` for `member`, which claims it as it
/// imports the space, and return it: its new number, should the hub
/// renumber it, or else the one the directory lists it with, if any.
pub(super) fn keep_for_claim(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
) -> Result<Option<SpaceNumber>> {
    let Some(number) = renumbering(tx, id)?.or(of_listed(tx, id)?) else {
        return Ok(None);
    };
    keep_for_space(tx, member, id, number)?;
    Ok(Some(number))
}

/// Keep `number` for `member`'s space `id`, which it claimed from the pool
/// and recorded, until it lists the space.
pub(super) fn keep_for_pooled_claim(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    number: SpaceNumber,
) -> Result<()> {
    keep_for_space(tx, member, id, number)
}

/// Keep `number` for `member`'s space `id`, in place of whatever the hub
/// kept it for.
fn keep_for_space(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    number: SpaceNumber,
) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_numbers(number, member_id, space_id) VALUES (?1,?2,?3)
         ON CONFLICT(number) DO UPDATE SET member_id=excluded.member_id,
            space_id=excluded.space_id, reserved=NULL",
        params![number, member, id],
    )?;
    Ok(())
}

/// Whether a machine other than `member` records the space `id`, as the
/// directory lists it or the hub keeps its number.
pub(super) fn recorded_elsewhere(tx: &Connection, member: &MemberId, id: &SpaceId) -> Result<bool> {
    shoal_store::exists(
        tx,
        "SELECT 1 FROM hub_numbers WHERE space_id=?1 AND member_id!=?2
         UNION ALL SELECT 1 FROM hub_spaces WHERE space_id=?1 AND member_id!=?2",
        params![id, member],
    )
}

/// The number the pooled space `id`, which `member` sends to the pool,
/// keeps there: `number`, which `member` took from its spares or the space
/// held on `member`, unless something else holds it, which gives the space
/// the smallest free one instead. The spare stops being `member`'s, since
/// the pool holds it from now on.
pub(super) fn take_for_pool(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    number: SpaceNumber,
) -> Result<SpaceNumber> {
    let holders = Holders::read(tx)?;
    // A machine that has yet to hear its spares numbers nothing itself,
    // and space 0 is the user's.
    let unnumbered = number == SpaceNumber::default();
    let number = match unnumbered || holders.held_elsewhere(member, id, number) {
        true => holders.smallest_free(),
        false => number,
    };
    drop_spare(tx, member, number)?;
    // A return gives up the number the hub kept for the claimer's space.
    release(tx, member, id)?;
    Ok(number)
}

/// Drop `number` from the spares the hub keeps for `member`, if it is one.
fn drop_spare(tx: &Write<'_>, member: &MemberId, number: SpaceNumber) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_numbers WHERE number=?1 AND member_id=?2
            AND space_id IS NULL AND reserved IS NULL",
        params![number, member],
    )?;
    Ok(())
}

/// Drop the new number the hub keeps for `member`'s space `id`, which
/// ended there or holds another the hub kept for it.
pub(super) fn release(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_numbers WHERE space_id=?1 AND member_id=?2",
        params![id, member],
    )?;
    Ok(())
}

/// Keep `reserved`, every number `member` holds without a space, from
/// any other space.
pub(super) fn reserve_held(
    tx: &Write<'_>,
    member: &MemberId,
    reserved: &[SpaceNumber],
) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_reserved_numbers WHERE member_id=?1",
        [member],
    )?;
    for number in reserved {
        tx.execute(
            "INSERT INTO hub_reserved_numbers(member_id, number) VALUES (?1,?2)",
            params![member, number],
        )?;
    }
    Ok(())
}

/// Keep a new number for each number `member` reserves that another
/// machine held first, unless the hub keeps one for it already, and drop
/// the new numbers of those it no longer reserves.
pub(super) fn settle_reserved(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    drop_ended_reservations(tx, member)?;
    for reserved in Holders::read(tx)?.reserved_held_elsewhere(member) {
        let new = Holders::read(tx)?.smallest_free();
        reserve_in_place_of(tx, member, reserved, new)?;
    }
    Ok(())
}

/// Replace what the hub kept for `member` that `member` now holds without a
/// listed space of its own: a number it reserves for a removed space, or a
/// copy's number. A spare goes, and a space's new number gives way to
/// another.
pub(super) fn replace_held(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    for kept in Holders::read(tx)?.replaced_for(member) {
        forget_kept(tx, kept.number)?;
        if let Some(space) = kept.space {
            let new = Holders::read(tx)?.smallest_free();
            reserve(tx, member, Some(&space), new)?;
        }
    }
    Ok(())
}

/// Drop every number the hub keeps for `member`, as once it revoked it.
pub(super) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    for forgotten in [
        "DELETE FROM hub_numbers WHERE member_id=?1",
        "DELETE FROM hub_reserved_numbers WHERE member_id=?1",
    ] {
        tx.execute(forgotten, [member])?;
    }
    Ok(())
}

/// Whether `number`, which `member`'s space `id` took, is a number the hub
/// kept for `member` other than another space's new one, which the listing
/// holds from now on.
fn took_kept(tx: &Write<'_>, member: &MemberId, id: &SpaceId, number: SpaceNumber) -> Result<bool> {
    let taken = tx.execute(
        "DELETE FROM hub_numbers WHERE number=?1 AND member_id=?2
            AND (space_id IS NULL OR space_id=?3)",
        params![number, member, id],
    )?;
    Ok(taken > 0)
}

/// The number the directory lists the space `id` with.
fn listed_number(tx: &Connection, id: &SpaceId) -> Result<SpaceNumber> {
    of_listed(tx, id)?.ok_or_else(|| anyhow::anyhow!("the hub lists no space {id}"))
}

/// The number the directory lists the space `id` with, if it lists it.
pub(super) fn of_listed(tx: &Connection, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    let listing: Option<Json<ListingRecord>> = tx
        .query_row(
            "SELECT record FROM hub_spaces WHERE space_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(listing.map(|listing| listing.into_inner().number))
}

/// Drop `number`, which the hub kept for a machine.
fn forget_kept(tx: &Write<'_>, number: SpaceNumber) -> Result<()> {
    tx.execute("DELETE FROM hub_numbers WHERE number=?1", [number])?;
    Ok(())
}

/// Keep `number` for `member`: for its space `space`, or as a spare.
fn reserve(
    tx: &Write<'_>,
    member: &MemberId,
    space: Option<&SpaceId>,
    number: SpaceNumber,
) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_numbers(number, member_id, space_id) VALUES (?1,?2,?3)",
        params![number, member, space],
    )?;
    Ok(())
}

/// Keep `number` for `member` in place of `reserved`, a number it holds
/// without a space.
fn reserve_in_place_of(
    tx: &Write<'_>,
    member: &MemberId,
    reserved: SpaceNumber,
    number: SpaceNumber,
) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_numbers(number, member_id, reserved) VALUES (?1,?2,?3)",
        params![number, member, reserved],
    )?;
    Ok(())
}

/// Drop the new numbers the hub keeps for numbers `member` no longer
/// holds without a space.
fn drop_ended_reservations(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_numbers WHERE member_id=?1 AND reserved IS NOT NULL
            AND reserved NOT IN (SELECT number FROM hub_reserved_numbers WHERE member_id=?1)",
        [member],
    )?;
    Ok(())
}

/// The new number the hub keeps for the space `id`, if it renumbers it.
fn renumbering(tx: &Connection, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    Ok(tx
        .query_row(
            "SELECT number FROM hub_numbers WHERE space_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

/// The spare numbers the hub keeps for `member`, smallest first.
fn spares(tx: &Connection, member: &MemberId) -> Result<Vec<SpaceNumber>> {
    let mut statement = tx.prepare(
        "SELECT number FROM hub_numbers WHERE member_id=?1 AND space_id IS NULL
            AND reserved IS NULL ORDER BY number",
    )?;
    let numbers = statement.query_map([member], |row| row.get(0))?;
    Ok(numbers.collect::<rusqlite::Result<_>>()?)
}

/// The spaces of `member` the hub renumbers, each with its new number.
fn renumbered(tx: &Connection, member: &MemberId) -> Result<Vec<Renumbering>> {
    let mut statement = tx.prepare(
        "SELECT space_id, number FROM hub_numbers
            WHERE member_id=?1 AND space_id IS NOT NULL ORDER BY number",
    )?;
    let renumbered = statement.query_map([member], |row| {
        Ok(Renumbering {
            space: row.get(0)?,
            number: row.get(1)?,
        })
    })?;
    Ok(renumbered.collect::<rusqlite::Result<_>>()?)
}

/// The numbers `member` holds without a space that the hub renumbers, each
/// with its new number.
fn renumbered_reserved(tx: &Connection, member: &MemberId) -> Result<Vec<ReservedRenumbering>> {
    let mut statement = tx.prepare(
        "SELECT reserved, number FROM hub_numbers
            WHERE member_id=?1 AND reserved IS NOT NULL ORDER BY reserved",
    )?;
    let renumbered = statement.query_map([member], |row| {
        Ok(ReservedRenumbering {
            from: row.get(0)?,
            to: row.get(1)?,
        })
    })?;
    Ok(renumbered.collect::<rusqlite::Result<_>>()?)
}

mod holders;
#[cfg(test)]
mod tests;
