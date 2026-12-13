use std::collections::BTreeSet;

use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_store::State;

use super::super::stored::{CopyKind, ListingKind};
use super::{NumberKind, ReservedKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Holding {
    pub member: MemberId,
    pub space: SpaceId,
    pub number: SpaceNumber,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Kept {
    pub number: SpaceNumber,
    pub member: MemberId,
    pub space: Option<SpaceId>,
    pub reserved: Option<SpaceNumber>,
}

#[derive(Debug, Default)]
pub(super) struct Holders {
    pub listed: Vec<Holding>,
    pub copies: Vec<Holding>,
    pub kept: Vec<Kept>,
    pub reserved: Vec<(MemberId, SpaceNumber)>,
    pub pooled: Vec<(SpaceId, SpaceNumber)>,
}

impl Holders {
    pub fn read(state: &State) -> Self {
        let listed = (state.all::<ListingKind>()).map(|listing| Holding {
            member: listing.member_id.clone(),
            space: listing.space_id.clone(),
            number: listing.number,
        });
        let copies = (state.all::<CopyKind>()).map(|copy| Holding {
            member: copy.member_id.clone(),
            space: copy.space_id.clone(),
            number: copy.number,
        });
        let pooled = crate::pool::numbers(state);
        Self {
            listed: listed.collect(),
            copies: copies.collect(),
            kept: kept(state),
            reserved: reserved(state),
            pooled: pooled
                .map(|(space, number)| (space.clone(), number))
                .collect(),
        }
    }

    fn held(&self) -> impl Iterator<Item = (&MemberId, SpaceNumber, Option<&SpaceId>)> {
        let reserved = (self.reserved.iter()).map(|(member, number)| (member, *number, None));
        let copies =
            (self.copies.iter()).map(|copy| (&copy.member, copy.number, Some(&copy.space)));
        reserved.chain(copies)
    }

    fn held_by(&self, member: &MemberId) -> BTreeSet<SpaceNumber> {
        (self.held())
            .filter(|(holder, ..)| *holder == member)
            .map(|(_, number, _)| number)
            .collect()
    }

    pub fn replaced_for(self, member: &MemberId) -> Vec<Kept> {
        let held = self.held_by(member);
        (self.kept.into_iter())
            .filter(|kept| &kept.member == member && held.contains(&kept.number))
            .collect()
    }

    fn keeps_in_place_of(&self, member: &MemberId, reserved: SpaceNumber) -> bool {
        (self.kept.iter()).any(|kept| &kept.member == member && kept.reserved == Some(reserved))
    }

    fn renumbers(&self, id: &SpaceId) -> bool {
        (self.kept.iter()).any(|kept| kept.space.as_ref() == Some(id))
    }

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

    pub fn held_elsewhere(&self, member: &MemberId, id: &SpaceId, number: SpaceNumber) -> bool {
        let kept = (self.kept.iter()).any(|kept| {
            kept.number == number
                && (&kept.member != member || kept.space.as_ref().is_some_and(|space| space != id))
        });
        kept || self.held_by_another(member, Some(id), number)
    }

    pub fn smallest_free(&self) -> SpaceNumber {
        let held = (self.listed.iter().map(|listed| listed.number))
            .chain(self.kept.iter().map(|kept| kept.number))
            .chain(self.held().map(|(_, number, _)| number))
            .chain(self.pooled.iter().map(|(_, number)| *number));
        SpaceNumber::smallest_free(held)
    }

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

fn kept(state: &State) -> Vec<Kept> {
    (state.all::<NumberKind>())
        .map(|kept| Kept {
            number: kept.number,
            member: kept.member_id.clone(),
            space: kept.space_id().cloned(),
            reserved: kept.reserved(),
        })
        .collect()
}

fn reserved(state: &State) -> Vec<(MemberId, SpaceNumber)> {
    (state.all::<ReservedKind>())
        .map(|reserved| (reserved.member_id.clone(), reserved.number))
        .collect()
}

#[cfg(test)]
mod tests;
