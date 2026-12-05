//! The hub's records of its machines' spaces: one owner per space ID, and
//! the copies other machines report under it.
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::{Context as _, Result};
use rusqlite::{Connection, OptionalExtension as _, params};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::directory::{
    Conflict, Keeps, Kept, KeptRemoved, Listed, Report, SpaceSummary,
};

use super::{
    super::members,
    numbers, repositories,
    stored::{CopyRecord, ListingRecord, Stored, StoredCopy, StoredListing},
};
use crate::kept_messages::KeptMessage;
use crate::{log, time::UnixTime};
use shoal_store::records::Json;

/// Apply `member`'s `report`, and the conflicts it newly raised: the space
/// IDs it reported that another machine owns. A member the hub revoked
/// meanwhile, whose spaces left the directory, is refused.
pub(super) fn apply(tx: &Write<'_>, member: &MemberId, report: Report) -> Result<Vec<Conflict>> {
    ensure_admitted(tx, member)?;
    let (changed, removed) = match report {
        Report::Whole(spaces) => {
            let reported: HashSet<&SpaceId> = spaces.iter().map(|space| &space.id).collect();
            let gone = (held(tx, member)?.into_iter())
                .filter(|id| !reported.contains(id))
                .collect();
            (spaces, gone)
        }
        Report::Changes { changed, removed } => (changed, removed),
    };
    for space in &removed {
        release(tx, member, space)?;
    }
    let now = UnixTime::now();
    let mut conflicts = Vec::new();
    for space in &changed {
        conflicts.extend(record(tx, member, space, now)?);
    }
    Ok(conflicts)
}

/// Forget every space and repository of `member`, as once the hub revoked
/// it; another machine's copy takes the place of each space it owned.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    drop_claims(tx, member)?;
    keep(tx, member, &KeptRemoved::default())?;
    numbers::forget(tx, member)?;
    repositories::forget(tx, member)?;
    for space in held(tx, member)? {
        release(tx, member, &space)?;
    }
    Ok(())
}

/// The spaces the directory lists, as the store keeps them.
pub(crate) fn listed_spaces(tx: &Connection) -> Result<Vec<Listed>> {
    Ok(read(tx)?.0)
}

/// Every space in the directory, by machine and number, and every copy
/// the directory leaves out.
pub(super) fn read(tx: &Connection) -> Result<(Vec<Listed>, Vec<Conflict>)> {
    let mut statement = tx.prepare(
        "SELECT member_id, space_id, summary, record FROM hub_spaces
            ORDER BY member_id, space_id",
    )?;
    let listed = statement.query_map([], |row| {
        let listing = row.get::<_, Json<ListingRecord>>(3)?.into_inner();
        let stored = Stored {
            number: listing.number,
            summary: row.get(2)?,
        };
        Ok((
            row.get(0)?,
            row.get::<_, SpaceId>(1)?,
            stored,
            listing.reported_at,
        ))
    })?;
    let mut spaces = Vec::new();
    for row in listed {
        let (machine, id, stored, reported_at): (MemberId, _, Stored, _) = row?;
        // The machine's next report replaces one this release no longer reads.
        let space = match stored.summary(&id) {
            Ok(space) => space,
            Err(error) => {
                log!("hub: left out space {id} of {machine}: {error:#}");
                continue;
            }
        };
        spaces.push(Listed {
            machine,
            space,
            reported_at,
        });
    }
    spaces.sort_by_key(|listed| listed.space.number);
    Ok((spaces, conflicts(tx)?))
}

/// Record that `member` keeps what `kept` lists of removed spaces, and
/// nothing of others.
pub(super) fn keep(tx: &Write<'_>, member: &MemberId, kept: &KeptRemoved) -> Result<()> {
    tx.execute("DELETE FROM hub_kept_removed WHERE member_id=?1", [member])?;
    let mut insert = tx.prepare(
        "INSERT OR IGNORE INTO hub_kept_removed(space_id, member_id, keeps) VALUES (?1,?2,?3)",
    )?;
    for keeps in Keeps::ALL {
        for space in kept.of(*keeps) {
            insert.execute(params![space, member, keeps])?;
        }
    }
    Ok(())
}

/// Every removed space a machine keeps something of, with that machine
/// and what it keeps.
pub(super) fn kept(tx: &Connection) -> Result<Vec<Kept>> {
    let mut statement = tx.prepare(
        "SELECT space_id, member_id, keeps FROM hub_kept_removed
            ORDER BY space_id, member_id, keeps",
    )?;
    let kept = statement.query_map([], |row| {
        Ok(Kept {
            space: row.get(0)?,
            machine: row.get(1)?,
            keeps: row.get(2)?,
        })
    })?;
    Ok(kept.collect::<rusqlite::Result<_>>()?)
}

/// The machine that owns the space `id`, if any reported it.
pub(crate) fn owner(tx: &Connection, id: &SpaceId) -> Result<Option<MemberId>> {
    Ok(tx
        .query_row(
            "SELECT member_id FROM hub_spaces WHERE space_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

/// The spaces the directory lists under `member`.
pub(crate) fn listed_under(tx: &Connection, member: &MemberId) -> Result<Vec<SpaceId>> {
    let mut statement = tx.prepare("SELECT space_id FROM hub_spaces WHERE member_id=?1")?;
    let ids = statement.query_map([member], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

/// The IDs of the spaces `member` reported, owned or copies.
fn held(tx: &Connection, member: &MemberId) -> Result<Vec<SpaceId>> {
    let mut statement = tx.prepare(
        "SELECT space_id FROM hub_spaces WHERE member_id=?1
         UNION SELECT space_id FROM hub_space_copies WHERE member_id=?1",
    )?;
    let ids = statement.query_map([member], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

/// Record `member`'s `space`. It is the owner's when no other machine owns
/// its ID or `member` claimed it, and otherwise a copy. A new copy raises a
/// conflict, unless another machine took the space over from `member`. A
/// copy `member` handed over stays a copy until its space ends there, even
/// once the machine that took it over ended its own.
fn record(
    tx: &Write<'_>,
    member: &MemberId,
    space: &SpaceSummary,
    now: UnixTime,
) -> Result<Option<Conflict>> {
    let summary = Stored::of(space).context("write a space summary")?;
    match owner(tx, &space.id)? {
        Some(owner) if &owner != member && take_claim(tx, &space.id, member)? => {
            hand_over(tx, &space.id, now)?;
            own(tx, member, &space.id, &summary, now)?;
            Ok(None)
        }
        Some(owner) if &owner != member => {
            // A copy taken over from the machine conflicts with nothing,
            // as that machine retires it.
            let new = !has_copy(tx, &space.id, member)?
                && !crate::packages::handovers::claims::taken_over_from(tx, &space.id, member)?;
            keep_copy(tx, member, &space.id, &summary, now)?;
            Ok(new.then(|| Conflict {
                space: space.id.clone(),
                name: space.name.clone(),
                owner,
                copy: member.clone(),
                since: now,
            }))
        }
        None if handed_over(tx, &space.id, member)? && !claimed_by(tx, &space.id, member)? => {
            keep_copy(tx, member, &space.id, &summary, now)?;
            Ok(None)
        }
        // A claim is spent once its machine owns the space, however it
        // came to: the machine it moved from may have ended it first.
        _ => {
            take_claim(tx, &space.id, member)?;
            own(tx, member, &space.id, &summary, now)?;
            Ok(None)
        }
    }
}

/// Keep `member`'s `summary` of the space `id` as a copy, first reported
/// `now` unless it was before.
fn keep_copy(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    summary: &Stored,
    now: UnixTime,
) -> Result<()> {
    let copy = StoredCopy {
        number: summary.number,
        since: copy_since(tx, id, member)?.unwrap_or(now),
    };
    write_copy(tx, (id, member), &summary.summary, copy)
}

/// Write `member`'s copy of the space `id` with `summary` and `copy`,
/// keeping whether it was handed over.
fn write_copy(
    tx: &Write<'_>,
    (id, member): (&SpaceId, &MemberId),
    summary: &Json<KeptMessage>,
    copy: StoredCopy,
) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_space_copies(space_id, member_id, summary, record)
         VALUES (?1,?2,?3,?4)
         ON CONFLICT(space_id, member_id) DO UPDATE
            SET summary=excluded.summary, record=excluded.record",
        params![id, member, summary, Json::<CopyRecord>::new(copy)],
    )?;
    Ok(())
}

/// Since when `member` reported a copy of the space `id`, none while it
/// keeps none.
fn copy_since(tx: &Connection, id: &SpaceId, member: &MemberId) -> Result<Option<UnixTime>> {
    let copy: Option<Json<CopyRecord>> = tx
        .query_row(
            "SELECT record FROM hub_space_copies WHERE space_id=?1 AND member_id=?2",
            params![id, member],
            |row| row.get(0),
        )
        .optional()?;
    Ok(copy.map(|copy| copy.into_inner().since))
}

/// Record `member` as the owner of the space `id`, with its `summary`, in
/// place of any copy of it `member` kept, and settle the number it lists.
fn own(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    summary: &Stored,
    now: UnixTime,
) -> Result<()> {
    drop_copy(tx, member, id)?;
    let listing = StoredListing {
        number: summary.number,
        reported_at: now,
    };
    write_listing(tx, (id, member), &summary.summary, listing)?;
    numbers::settle(tx, member, id)
}

/// List `member`'s space `id` with `summary` and `listing`, in place of
/// whichever machine the directory listed it under, whose package of it
/// goes.
fn write_listing(
    tx: &Write<'_>,
    (id, member): (&SpaceId, &MemberId),
    summary: &Json<KeptMessage>,
    listing: StoredListing,
) -> Result<()> {
    upsert_listing(tx, (id, member), summary, listing)?;
    crate::packages::listed(tx, id, Some(member)).map(drop)
}

/// Write the directory's listing of the space `id` under `member`.
fn upsert_listing(
    tx: &Write<'_>,
    (id, member): (&SpaceId, &MemberId),
    summary: &Json<KeptMessage>,
    listing: StoredListing,
) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_spaces(space_id, member_id, summary, record) VALUES (?1,?2,?3,?4)
         ON CONFLICT(space_id) DO UPDATE SET member_id=excluded.member_id,
            summary=excluded.summary, record=excluded.record",
        params![id, member, summary, Json::<ListingRecord>::new(listing)],
    )?;
    Ok(())
}

/// Record that `member` claims the space `id`, which it imports, unless the
/// hub revoked it meanwhile.
pub(super) fn claim(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    ensure_admitted(tx, member)?;
    write_claim(tx, member, id)
}

/// Record `member` as the one machine that claims the space `id`.
fn write_claim(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_space_claims(space_id, member_id) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET member_id=excluded.member_id",
        params![id, member],
    )?;
    Ok(())
}

/// The machine that owns the space `id`, as `asker` sees it: none while
/// `asker` claims it.
pub(super) fn owner_seen_by(
    tx: &Connection,
    id: &SpaceId,
    asker: &MemberId,
) -> Result<Option<MemberId>> {
    match claimed_by(tx, id, asker)? {
        true => Ok(None),
        false => owner(tx, id),
    }
}

/// Whether `member` claims the space `id`.
pub(super) fn claimed_by(tx: &Connection, id: &SpaceId, member: &MemberId) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_space_claims WHERE space_id=?1 AND member_id=?2)",
        params![id, member],
        |row| row.get(0),
    )?)
}

/// Drop every claim of `member`.
fn drop_claims(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute("DELETE FROM hub_space_claims WHERE member_id=?1", [member])?;
    Ok(())
}

/// Whether `member` claimed the space `id`, a claim this spends.
pub(super) fn take_claim(tx: &Write<'_>, id: &SpaceId, member: &MemberId) -> Result<bool> {
    let taken = tx.execute(
        "DELETE FROM hub_space_claims WHERE space_id=?1 AND member_id=?2",
        params![id, member],
    )?;
    Ok(taken > 0)
}

/// Keep the owner's space `id` as a copy its machine retires, as the
/// machine that claimed it takes the ID over; the copy goes once its space
/// ends there, and never takes the ID back.
fn hand_over(tx: &Write<'_>, id: &SpaceId, now: UnixTime) -> Result<()> {
    let Some((owner, summary, listing)) = listing(tx, id)? else {
        return Ok(());
    };
    let copy = StoredCopy {
        number: listing.number,
        since: copy_since(tx, id, &owner)?.unwrap_or(now),
    };
    write_copy(tx, (id, &owner), &summary, copy)?;
    mark_handed_over(tx, id, &owner)
}

/// The machine the directory lists the space `id` under, with its summary
/// and listing, none for a space it does not list.
fn listing(
    tx: &Connection,
    id: &SpaceId,
) -> Result<Option<(MemberId, Json<KeptMessage>, StoredListing)>> {
    let listed: Option<(MemberId, Json<KeptMessage>, Json<ListingRecord>)> = tx
        .query_row(
            "SELECT member_id, summary, record FROM hub_spaces WHERE space_id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(listed.map(|(owner, summary, listing)| (owner, summary, listing.into_inner())))
}

/// Record that `member` handed its copy of the space `id` over.
fn mark_handed_over(tx: &Write<'_>, id: &SpaceId, member: &MemberId) -> Result<()> {
    tx.execute(
        "UPDATE hub_space_copies SET handed_over=1 WHERE space_id=?1 AND member_id=?2",
        params![id, member],
    )?;
    Ok(())
}

/// Whether `member` reported a copy of the space `id` before.
fn has_copy(tx: &Connection, id: &SpaceId, member: &MemberId) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_space_copies WHERE space_id=?1 AND member_id=?2)",
        params![id, member],
        |row| row.get(0),
    )?)
}

/// Whether `member` keeps a copy of the space `id` it handed over.
fn handed_over(tx: &Connection, id: &SpaceId, member: &MemberId) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_space_copies
            WHERE space_id=?1 AND member_id=?2 AND handed_over)",
        params![id, member],
        |row| row.get(0),
    )?)
}

/// Drop `member`'s space `id`, owned or a copy; the earliest copy of one it
/// owned takes its place.
fn release(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    numbers::release(tx, member, id)?;
    drop_copy(tx, member, id)?;
    if disown(tx, member, id)? {
        promote_earliest_copy(tx, id)?;
    }
    Ok(())
}

/// Drop the space `id`, with `member`'s package of it, from the directory
/// if `member` owns it, and whether it did.
fn disown(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<bool> {
    if owner(tx, id)?.as_ref() != Some(member) {
        return Ok(false);
    }
    crate::packages::listed(tx, id, None)?;
    drop_listing(tx, member, id)?;
    Ok(true)
}

/// Drop the directory's listing of `member`'s space `id`.
fn drop_listing(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_spaces WHERE space_id=?1 AND member_id=?2",
        params![id, member],
    )?;
    Ok(())
}

/// Drop `member`'s copy of the space `id`, if it kept one.
fn drop_copy(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_space_copies WHERE space_id=?1 AND member_id=?2",
        params![id, member],
    )?;
    Ok(())
}

/// Make the earliest copy of the space `id`, which no machine owns now, the
/// owner's. A copy its machine handed over does not count, since that
/// machine retires it.
fn promote_earliest_copy(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    if let Some((copy, since, summary)) = earliest(copies_kept(tx, id)?) {
        drop_copy(tx, &copy, id)?;
        own(tx, &copy, id, &summary, since)?;
    }
    Ok(())
}

/// The copies of the space `id` but those handed over, each with its
/// machine and since when that machine reported it.
fn copies_kept(tx: &Connection, id: &SpaceId) -> Result<Vec<(MemberId, UnixTime, Stored)>> {
    let mut statement = tx.prepare(
        "SELECT member_id, summary, record FROM hub_space_copies
         WHERE space_id=?1 AND NOT handed_over",
    )?;
    let copies = statement.query_map([id], |row| {
        let copy = row.get::<_, Json<CopyRecord>>(2)?.into_inner();
        let stored = Stored {
            number: copy.number,
            summary: row.get(1)?,
        };
        Ok((row.get(0)?, copy.since, stored))
    })?;
    Ok(copies.collect::<rusqlite::Result<_>>()?)
}

/// The copy whose machine reported it first, by machine ID among those that
/// reported at once.
fn earliest<T>(copies: Vec<(MemberId, UnixTime, T)>) -> Option<(MemberId, UnixTime, T)> {
    (copies.into_iter()).min_by(|(a, a_since, _), (b, b_since, _)| (a_since, a).cmp(&(b_since, b)))
}

/// Every copy the directory leaves out but one handed over, which its
/// machine retires, with the machine that owns its ID.
fn conflicts(tx: &Connection) -> Result<Vec<Conflict>> {
    let mut conflicts = Vec::new();
    for (since, space, (copy, stored, owner)) in oldest_first(conflicting_copies(tx)?) {
        let summary = match stored.summary(&space) {
            Ok(summary) => summary,
            Err(error) => {
                log!("hub: left out the copy of {space} on {copy}: {error:#}");
                continue;
            }
        };
        conflicts.push(Conflict {
            name: summary.name,
            space,
            owner,
            copy,
            since,
        });
    }
    Ok(conflicts)
}

/// A copy's machine and summary, with the machine that owns its space's ID.
type Conflicting = (MemberId, Stored, MemberId);

/// Each copy but one handed over of a space another machine owns, with
/// since when its machine reported it and the space's ID.
fn conflicting_copies(tx: &Connection) -> Result<Vec<(UnixTime, SpaceId, Conflicting)>> {
    let mut statement = tx.prepare(
        "SELECT c.space_id, c.member_id, c.summary, c.record, s.member_id
         FROM hub_space_copies c JOIN hub_spaces s USING (space_id)
         WHERE NOT c.handed_over",
    )?;
    let rows = statement.query_map([], |row| {
        let copy = row.get::<_, Json<CopyRecord>>(3)?.into_inner();
        let stored = Stored {
            number: copy.number,
            summary: row.get(2)?,
        };
        Ok((copy.since, row.get(0)?, (row.get(1)?, stored, row.get(4)?)))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The copies of `copies` by since when their machines reported them, then
/// by space ID.
fn oldest_first<T>(mut copies: Vec<(UnixTime, SpaceId, T)>) -> Vec<(UnixTime, SpaceId, T)> {
    copies.sort_by(|(a_since, a, _), (b_since, b, _)| (a_since, a).cmp(&(b_since, b)));
    copies
}

/// Record `member`'s space `id` as listed, numbered `number`, with the
/// summary `fields` hold but its ID and number, as tests seed the directory.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn seed_listed(
    tx: &Write<'_>,
    member: &MemberId,
    (id, number): (&SpaceId, shoal_ids::space_ids::SpaceNumber),
    fields: &serde_json::Value,
) -> Result<()> {
    let listing = StoredListing {
        number,
        reported_at: UnixTime::from_seconds(0),
    };
    tx.execute(
        "INSERT INTO hub_spaces(space_id, member_id, summary, record) VALUES (?1,?2,?3,?4)",
        params![
            id,
            member,
            crate::kept_messages::column(fields)?,
            Json::<ListingRecord>::new(listing)
        ],
    )?;
    Ok(())
}

/// Refuse what `member` records once the hub revoked it, in the
/// transaction that records it, so nothing of it outlasts the revocation.
fn ensure_admitted(tx: &Connection, member: &MemberId) -> Result<()> {
    anyhow::ensure!(
        members::admitted(tx, member)?,
        "the hub revoked this machine's credential"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
