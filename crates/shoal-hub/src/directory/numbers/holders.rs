//! What holds each space number across the hub, read in one go, and the
//! decisions the numbering makes over it.
use std::collections::BTreeSet;

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_store::records::Json;

use super::super::stored::{CopyRecord, ListingRecord};

/// A number a machine's space holds, listed or a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Holding {
    pub member: MemberId,
    pub space: SpaceId,
    pub number: SpaceNumber,
}

/// A number the hub keeps for a machine: a space's new one, one in place
/// of a number the machine reserves, or a spare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Kept {
    pub number: SpaceNumber,
    pub member: MemberId,
    pub space: Option<SpaceId>,
    pub reserved: Option<SpaceNumber>,
}

/// Everything that holds a space number.
#[derive(Debug, Default)]
pub(super) struct Holders {
    /// The spaces the directory lists.
    pub listed: Vec<Holding>,
    /// The copies of spaces other machines own.
    pub copies: Vec<Holding>,
    pub kept: Vec<Kept>,
    /// The numbers each machine holds without a space.
    pub reserved: Vec<(MemberId, SpaceNumber)>,
    /// The numbers of the spaces that wait in the pool, which no machine
    /// records.
    pub pooled: Vec<(SpaceId, SpaceNumber)>,
}

impl Holders {
    pub fn read(tx: &Connection) -> Result<Self> {
        Ok(Self {
            listed: holdings::<ListingRecord>(tx, "hub_spaces", |listing| listing.number)?,
            copies: holdings::<CopyRecord>(tx, "hub_space_copies", |copy| copy.number)?,
            kept: kept(tx)?,
            reserved: reserved(tx)?,
            pooled: pooled(tx)?,
        })
    }

    /// What a machine holds without a listed space of its own: each number
    /// it reserves, without a space, and each copy's number, with its
    /// space.
    fn held(&self) -> impl Iterator<Item = (&MemberId, SpaceNumber, Option<&SpaceId>)> {
        let reserved = (self.reserved.iter()).map(|(member, number)| (member, *number, None));
        let copies =
            (self.copies.iter()).map(|copy| (&copy.member, copy.number, Some(&copy.space)));
        reserved.chain(copies)
    }

    /// The numbers `member` holds without a listed space of its own.
    fn held_by(&self, member: &MemberId) -> BTreeSet<SpaceNumber> {
        (self.held())
            .filter(|(holder, ..)| *holder == member)
            .map(|(_, number, _)| number)
            .collect()
    }

    /// What the hub keeps for `member` that `member` now holds without a
    /// listed space of its own, which the hub replaces.
    pub fn replaced_for(self, member: &MemberId) -> Vec<Kept> {
        let held = self.held_by(member);
        (self.kept.into_iter())
            .filter(|kept| &kept.member == member && held.contains(&kept.number))
            .collect()
    }

    /// Whether the hub keeps a new number for `member` in place of
    /// `reserved`, a number it holds without a space.
    fn keeps_in_place_of(&self, member: &MemberId, reserved: SpaceNumber) -> bool {
        (self.kept.iter()).any(|kept| &kept.member == member && kept.reserved == Some(reserved))
    }

    /// Whether the hub gives the space `id` a new number.
    fn renumbers(&self, id: &SpaceId) -> bool {
        (self.kept.iter()).any(|kept| kept.space.as_ref() == Some(id))
    }

    /// Whether another machine than `member` holds `number`, but for
    /// `member`'s space `id`: its listed space, unless the hub renumbers
    /// that space, or a number it holds without a listed space, unless the
    /// hub keeps a new one in its place. A copy of `id` does not count.
    fn held_by_another(
        &self,
        member: &MemberId,
        id: Option<&SpaceId>,
        number: SpaceNumber,
    ) -> bool {
        let listed = self.listed.iter().any(|listed| {
            listed.number == number
                && &listed.member != member
                && Some(&listed.space) != id
                && !self.renumbers(&listed.space)
        });
        let held = self.held().any(|(holder, held, space)| {
            held == number
                && holder != member
                && (space.is_none() || space != id)
                && !self.keeps_in_place_of(holder, held)
        });
        let pooled = (self.pooled.iter()).any(|(space, held)| *held == number && Some(space) != id);
        listed || held || pooled
    }

    /// Whether something other than `member`'s space `id` holds `number`:
    /// another machine's listed space, what the hub keeps for another
    /// machine or space, or another machine without a listed space of its
    /// own. That machine's copy of this space does not count, nor a number
    /// the hub gives that machine a new one for.
    pub fn held_elsewhere(&self, member: &MemberId, id: &SpaceId, number: SpaceNumber) -> bool {
        let kept = (self.kept.iter()).any(|kept| {
            kept.number == number
                && (&kept.member != member || kept.space.as_ref().is_some_and(|space| space != id))
        });
        kept || self.held_by_another(member, Some(id), number)
    }

    /// The smallest number no listed space or machine holds and the hub
    /// keeps for none.
    pub fn smallest_free(&self) -> SpaceNumber {
        let held: BTreeSet<u32> = (self.listed.iter().map(|listed| listed.number))
            .chain(self.kept.iter().map(|kept| kept.number))
            .chain(self.held().map(|(_, number, _)| number))
            .chain(self.pooled.iter().map(|(_, number)| *number))
            .map(SpaceNumber::get)
            .collect();
        let free = (1..).find(|number| !held.contains(number));
        SpaceNumber::new(free.expect("a number is free below u32::MAX"))
    }

    /// The numbers `member` reserves that another machine held first and
    /// the hub keeps no new number for yet, smallest first: another
    /// machine's listed space holds it, unless the hub renumbers that
    /// space, or what the hub keeps for another machine, or another
    /// machine's number without a listed space that keeps it.
    pub fn reserved_held_elsewhere(&self, member: &MemberId) -> Vec<SpaceNumber> {
        let own = (self.reserved.iter()).filter(|(holder, _)| holder == member);
        let mut numbers: Vec<_> = own
            .map(|(_, number)| *number)
            .filter(|number| !self.keeps_in_place_of(member, *number))
            .filter(|number| {
                let kept =
                    (self.kept.iter()).any(|kept| kept.number == *number && &kept.member != member);
                kept || self.held_by_another(member, None, *number)
            })
            .collect();
        numbers.sort();
        numbers
    }
}

/// The number each row of `table`, whose record `R` holds it as `number`
/// reads, gives its machine's space.
fn holdings<R>(
    tx: &Connection,
    table: &str,
    number: impl Fn(&R::Value) -> SpaceNumber,
) -> Result<Vec<Holding>>
where
    R: shoal_store::records::StoredRecord,
{
    let mut statement = tx.prepare(&format!("SELECT member_id, space_id, record FROM {table}"))?;
    let rows = statement.query_map([], |row| {
        let record = row.get::<_, Json<R>>(2)?.into_inner();
        Ok(Holding {
            member: row.get(0)?,
            space: row.get(1)?,
            number: number(&record),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn kept(tx: &Connection) -> Result<Vec<Kept>> {
    let mut statement =
        tx.prepare("SELECT number, member_id, space_id, reserved FROM hub_numbers")?;
    let rows = statement.query_map([], |row| {
        Ok(Kept {
            number: row.get(0)?,
            member: row.get(1)?,
            space: row.get(2)?,
            reserved: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn reserved(tx: &Connection) -> Result<Vec<(MemberId, SpaceNumber)>> {
    let mut statement = tx.prepare("SELECT member_id, number FROM hub_reserved_numbers")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn pooled(tx: &Connection) -> Result<Vec<(SpaceId, SpaceNumber)>> {
    let mut statement = tx.prepare("SELECT space_id, number FROM hub_pool")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
