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

use super::{super::members, numbers, repositories, stored::Stored, takeovers};
use crate::{log, time::UnixTime};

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
    tx.execute("DELETE FROM hub_space_claims WHERE member_id=?1", [member])?;
    tx.execute("DELETE FROM hub_kept_removed WHERE member_id=?1", [member])?;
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
        "SELECT member_id, space_id, number, summary, reported_at FROM hub_spaces
            ORDER BY member_id, space_id",
    )?;
    let listed = statement.query_map([], |row| {
        let stored = Stored {
            number: row.get(2)?,
            summary: row.get(3)?,
        };
        Ok((row.get(0)?, row.get::<_, SpaceId>(1)?, stored, row.get(4)?))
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
            let new =
                !has_copy(tx, &space.id, member)? && !takeovers::taken_from(tx, &space.id, member)?;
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
    tx.execute(
        "INSERT INTO hub_space_copies(space_id, member_id, number, summary, since)
         VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(space_id, member_id) DO UPDATE
            SET number=excluded.number, summary=excluded.summary",
        params![id, member, summary.number, summary.summary, now],
    )?;
    Ok(())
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
    tx.execute(
        "INSERT INTO hub_spaces(space_id, member_id, number, summary, reported_at)
         VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(space_id) DO UPDATE SET member_id=excluded.member_id,
            number=excluded.number, summary=excluded.summary,
            reported_at=excluded.reported_at",
        params![id, member, summary.number, summary.summary, now],
    )?;
    numbers::settle(tx, member, id)
}

/// Record that `member` claims the space `id`, which it imports, unless the
/// hub revoked it meanwhile.
pub(super) fn claim(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    ensure_admitted(tx, member)?;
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

/// Whether `member` claimed the space `id`, a claim this spends.
fn take_claim(tx: &Write<'_>, id: &SpaceId, member: &MemberId) -> Result<bool> {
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
    tx.execute(
        "INSERT INTO hub_space_copies(space_id, member_id, number, summary, since, handed_over)
         SELECT space_id, member_id, number, summary, ?2, 1 FROM hub_spaces WHERE space_id=?1
         ON CONFLICT(space_id, member_id) DO UPDATE
            SET number=excluded.number, summary=excluded.summary, handed_over=1",
        params![id, now],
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

/// Drop the space `id` from the directory if `member` owns it, and whether
/// it did.
fn disown(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<bool> {
    let owned = tx.execute(
        "DELETE FROM hub_spaces WHERE space_id=?1 AND member_id=?2",
        params![id, member],
    )?;
    Ok(owned > 0)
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
    let earliest: Option<(MemberId, Stored, UnixTime)> = tx
        .query_row(
            "SELECT member_id, number, summary, since FROM hub_space_copies
             WHERE space_id=?1 AND NOT handed_over
             ORDER BY since, member_id LIMIT 1",
            [id],
            |row| {
                let stored = Stored {
                    number: row.get(1)?,
                    summary: row.get(2)?,
                };
                Ok((row.get(0)?, stored, row.get(3)?))
            },
        )
        .optional()?;
    if let Some((copy, summary, since)) = earliest {
        drop_copy(tx, &copy, id)?;
        own(tx, &copy, id, &summary, since)?;
    }
    Ok(())
}

/// Every copy the directory leaves out but one handed over, which its
/// machine retires, with the machine that owns its ID.
fn conflicts(tx: &Connection) -> Result<Vec<Conflict>> {
    let mut statement = tx.prepare(
        "SELECT c.space_id, c.member_id, c.number, c.summary, c.since, s.member_id
         FROM hub_space_copies c JOIN hub_spaces s USING (space_id)
         WHERE NOT c.handed_over ORDER BY c.since, c.space_id",
    )?;
    let rows = statement.query_map([], |row| {
        let stored = Stored {
            number: row.get(2)?,
            summary: row.get(3)?,
        };
        Ok((
            row.get::<_, SpaceId>(0)?,
            row.get(1)?,
            stored,
            row.get(4)?,
            row.get(5)?,
        ))
    })?;
    let mut conflicts = Vec::new();
    for row in rows {
        let (space, copy, stored, since, owner): (SpaceId, MemberId, Stored, _, _) = row?;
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
