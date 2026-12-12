//! The hub's one sequence of space numbers across its machines.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::hub::numbering::{Numbering, Renumbering, ReservedRenumbering, Revision};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::stored::ListingKind;
use crate::members::record::HubMemberKind;
use holders::Holders;

shoal_store::stored_record! {
    /// A number the hub keeps for a machine: a space's new one, one in
    /// place of a number the machine reserves, or a spare.
    pub(crate) NumberKind(KeptNumber) kind hub_numbers {
        const REFERENCES: &'static [Reference<KeptNumber>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |kept| Some(Key::new(kept.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const UNIQUE: &'static [Index<KeptNumber>] = &[FOR_SPACE, IN_PLACE_OF];
        const INDEXES: &'static [Index<KeptNumber>] = &[KEPT_FOR];

        fn key(kept: &KeptNumber) -> Key {
            number_key(kept.number)
        }
    }
    schema = crate::SCHEMA;
    writer = NumberWriter;
    samples = tests::kept_numbers();
}

shoal_store::stored_record! {
    /// A number a machine holds without a space, as for a removed space's
    /// requests.
    pub(crate) ReservedKind(Reserved) kind hub_reserved_numbers {
        const REFERENCES: &'static [Reference<Reserved>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |reserved| Some(Key::new(reserved.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<Reserved>] = &[RESERVED_BY];

        fn key(reserved: &Reserved) -> Key {
            reserved_key(&reserved.member_id, reserved.number)
        }
    }
    schema = crate::SCHEMA;
    writer = ReservedWriter;
    samples = vec![Reserved {
        member_id: MemberId::from("laptop".to_owned()),
        number: SpaceNumber::new(5),
    }];
}

/// The new number of each space the hub renumbers, of which there is one.
const FOR_SPACE: Index<KeptNumber> = Index {
    name: "by_space",
    key: |kept| kept.space_id().map(|space| Key::new(space.as_str())),
};

/// The new number in place of each number a machine reserves, of which
/// there is one.
const IN_PLACE_OF: Index<KeptNumber> = Index {
    name: "by_reserved",
    key: |kept| {
        let reserved = kept.reserved()?;
        Some(Key::of(&[
            kept.member_id.as_str(),
            &reserved.get().to_string(),
        ]))
    },
};

/// The numbers the hub keeps for each machine.
pub(crate) const KEPT_FOR: Index<KeptNumber> = Index {
    name: "by_member",
    key: |kept| Some(Key::new(kept.member_id.as_str())),
};

/// The numbers each machine reserves.
pub(crate) const RESERVED_BY: Index<Reserved> = Index {
    name: "by_member",
    key: |reserved| Some(Key::new(reserved.member_id.as_str())),
};

/// A number the hub keeps for a machine, for one of its spaces, in place
/// of a number it reserves, or as a spare when neither.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct KeptNumber {
    pub(crate) number: SpaceNumber,
    pub(crate) member_id: MemberId,
    /// What the number is kept for; none for a spare.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) kept_for: Option<KeptFor>,
}

/// What the hub keeps a machine's number for, besides a spare.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum KeptFor {
    /// A space of the machine's.
    Space(SpaceId),
    /// The number the machine reserves without a space.
    InPlaceOf(SpaceNumber),
}

impl KeptNumber {
    /// The space it is kept for, if any.
    pub(crate) fn space_id(&self) -> Option<&SpaceId> {
        match &self.kept_for {
            Some(KeptFor::Space(space)) => Some(space),
            _ => None,
        }
    }

    /// The number the machine reserves that it is kept in place of, if
    /// any.
    pub(crate) fn reserved(&self) -> Option<SpaceNumber> {
        match self.kept_for {
            Some(KeptFor::InPlaceOf(reserved)) => Some(reserved),
            _ => None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Reserved {
    pub(crate) member_id: MemberId,
    pub(crate) number: SpaceNumber,
}

fn number_key(number: SpaceNumber) -> Key {
    Key::new(number.get().to_string())
}

fn reserved_key(member: &MemberId, number: SpaceNumber) -> Key {
    Key::of(&[member.as_str(), &number.get().to_string()])
}

/// The numbers the hub keeps for `member`.
fn kept_for_member<'s>(state: &'s State, member: &MemberId) -> Vec<&'s KeptNumber> {
    state
        .find::<NumberKind>(&KEPT_FOR, &Key::new(member.as_str()))
        .collect()
}

/// How many spare numbers the hub keeps for each machine.
const SPARES: usize = 3;

/// The numbers the hub keeps for `member`, its spares topped up to
/// [`SPARES`], in the answer of the revision `answered_in`.
pub(super) fn kept_for(
    tx: &Write<'_>,
    member: &MemberId,
    answered_in: Revision,
) -> Result<Numbering> {
    let mut spares = spares(&tx.state(), member);
    while spares.len() < SPARES {
        let number = Holders::read(&tx.state()).smallest_free();
        reserve(tx, member, None, number);
        spares.push(number);
    }
    spares.sort();
    Ok(Numbering {
        spares,
        renumbered: renumbered(&tx.state(), member),
        reserved: renumbered_reserved(&tx.state(), member),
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
    let number = listed_number(&tx.state(), id)?;
    if took_kept(tx, member, id, number) {
        // As where the machine holds the space's new number without a
        // space and gives it a spare instead.
        return release(tx, member, id);
    }
    let holders = Holders::read(&tx.state());
    if renumbering(&tx.state(), id).is_some() || !holders.held_elsewhere(member, id, number) {
        return Ok(());
    }
    reserve(tx, member, Some(id), holders.smallest_free());
    Ok(())
}

/// Keep the number of the space `id` for `member`, which claims it as it
/// imports the space, and return it: its new number, should the hub
/// renumber it, or else the one the directory lists it with, if any.
pub(super) fn keep_for_claim(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
) -> Result<Option<SpaceNumber>> {
    let Some(number) = of_space(&tx.state(), id) else {
        return Ok(None);
    };
    keep_for_space(tx, member, id, number);
    Ok(Some(number))
}

/// The number of the space `id`: its new number, should the hub renumber
/// it, or else the one the directory lists it with, if any.
pub(super) fn of_space(state: &State, id: &SpaceId) -> Option<SpaceNumber> {
    renumbering(state, id).or(of_listed(state, id))
}

/// Keep `number` for `member`'s space `id`, which it claimed from the pool
/// and recorded, until it lists the space.
pub(super) fn keep_for_pooled_claim(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    number: SpaceNumber,
) -> Result<()> {
    keep_for_space(tx, member, id, number);
    Ok(())
}

/// Keep `number` for `member`'s space `id`, in place of whatever the hub
/// kept it for.
fn keep_for_space(tx: &Write<'_>, member: &MemberId, id: &SpaceId, number: SpaceNumber) {
    reserve(tx, member, Some(id), number);
}

/// Whether a machine other than `member` records the space `id`, as the
/// directory lists it or the hub keeps its number.
pub(super) fn recorded_elsewhere(state: &State, member: &MemberId, id: &SpaceId) -> bool {
    let key = Key::new(id.as_str());
    let kept = state
        .find::<NumberKind>(&FOR_SPACE, &key)
        .any(|kept| &kept.member_id != member);
    let listed = state.get::<ListingKind>(&key);
    kept || listed.is_some_and(|listing| &listing.member_id != member)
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
    let holders = Holders::read(&tx.state());
    // A machine that has yet to hear its spares numbers nothing itself,
    // and space 0 is the user's.
    let unnumbered = number == SpaceNumber::default();
    let number = match unnumbered || holders.held_elsewhere(member, id, number) {
        true => holders.smallest_free(),
        false => number,
    };
    drop_spare(tx, member, number);
    // A return gives up the number the hub kept for the claimer's space.
    release(tx, member, id)?;
    Ok(number)
}

/// Drop `number` from the spares the hub keeps for `member`, if it is one.
fn drop_spare(tx: &Write<'_>, member: &MemberId, number: SpaceNumber) {
    let state = tx.state();
    let kept = state.get::<NumberKind>(&number_key(number));
    let spare = |kept: &KeptNumber| &kept.member_id == member && kept.kept_for.is_none();
    if kept.is_some_and(spare) {
        forget_kept(tx, number);
    }
}

/// Drop the new number the hub keeps for `member`'s space `id`, which
/// ended there or holds another the hub kept for it.
pub(super) fn release(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    let state = tx.state();
    for kept in state.find::<NumberKind>(&FOR_SPACE, &Key::new(id.as_str())) {
        if &kept.member_id == member {
            forget_kept(tx, kept.number);
        }
    }
    Ok(())
}

/// Keep `reserved`, every number `member` holds without a space, from
/// any other space.
pub(super) fn reserve_held(
    tx: &Write<'_>,
    member: &MemberId,
    reserved: &[SpaceNumber],
) -> Result<()> {
    forget_reserved(tx, member);
    for &number in reserved {
        let member_id = member.clone();
        tx.put(&ReservedWriter::new(), Reserved { member_id, number });
    }
    Ok(())
}

/// Forget every number `member` reserves.
fn forget_reserved(tx: &Write<'_>, member: &MemberId) {
    let state = tx.state();
    for reserved in state.find::<ReservedKind>(&RESERVED_BY, &Key::new(member.as_str())) {
        tx.remove(
            &ReservedWriter::new(),
            &reserved_key(member, reserved.number),
        );
    }
}

/// Keep a new number for each number `member` reserves that another
/// machine held first, unless the hub keeps one for it already, and drop
/// the new numbers of those it no longer reserves.
pub(super) fn settle_reserved(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    drop_ended_reservations(tx, member);
    for reserved in Holders::read(&tx.state()).reserved_held_elsewhere(member) {
        let new = Holders::read(&tx.state()).smallest_free();
        reserve_in_place_of(tx, member, reserved, new);
    }
    Ok(())
}

/// Replace what the hub kept for `member` that `member` now holds without a
/// listed space of its own: a number it reserves for a removed space, or a
/// copy's number. A spare goes, and a space's new number gives way to
/// another.
pub(super) fn replace_held(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    for kept in Holders::read(&tx.state()).replaced_for(member) {
        forget_kept(tx, kept.number);
        if let Some(space) = kept.space {
            let new = Holders::read(&tx.state()).smallest_free();
            reserve(tx, member, Some(&space), new);
        }
    }
    Ok(())
}

/// Drop every number the hub keeps for `member`, as once it revoked it.
pub(super) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    for kept in kept_for_member(&tx.state(), member) {
        forget_kept(tx, kept.number);
    }
    forget_reserved(tx, member);
    Ok(())
}

/// Whether `number`, which `member`'s space `id` took, is a number the hub
/// kept for `member` other than another space's new one, which the listing
/// holds from now on.
fn took_kept(tx: &Write<'_>, member: &MemberId, id: &SpaceId, number: SpaceNumber) -> bool {
    let state = tx.state();
    let kept = state.get::<NumberKind>(&number_key(number));
    let taken = kept.is_some_and(|kept| {
        &kept.member_id == member && kept.space_id().is_none_or(|space| space == id)
    });
    if taken {
        forget_kept(tx, number);
    }
    taken
}

/// The number the directory lists the space `id` with.
fn listed_number(state: &State, id: &SpaceId) -> Result<SpaceNumber> {
    of_listed(state, id).ok_or_else(|| anyhow::anyhow!("the hub lists no space {id}"))
}

/// The number the directory lists the space `id` with, if it lists it.
pub(super) fn of_listed(state: &State, id: &SpaceId) -> Option<SpaceNumber> {
    let listing = state.get::<ListingKind>(&Key::new(id.as_str()))?;
    Some(listing.number)
}

/// Drop `number`, which the hub kept for a machine.
fn forget_kept(tx: &Write<'_>, number: SpaceNumber) {
    tx.remove(&NumberWriter::new(), &number_key(number));
}

/// Keep `number` for `member`: for its space `space`, or as a spare.
fn reserve(tx: &Write<'_>, member: &MemberId, space: Option<&SpaceId>, number: SpaceNumber) {
    let kept = KeptNumber {
        number,
        member_id: member.clone(),
        kept_for: space.cloned().map(KeptFor::Space),
    };
    tx.put(&NumberWriter::new(), kept);
}

/// Keep `number` for `member` in place of `reserved`, a number it holds
/// without a space.
fn reserve_in_place_of(
    tx: &Write<'_>,
    member: &MemberId,
    reserved: SpaceNumber,
    number: SpaceNumber,
) {
    let kept = KeptNumber {
        number,
        member_id: member.clone(),
        kept_for: Some(KeptFor::InPlaceOf(reserved)),
    };
    tx.put(&NumberWriter::new(), kept);
}

/// Drop the new numbers the hub keeps for numbers `member` no longer
/// holds without a space.
fn drop_ended_reservations(tx: &Write<'_>, member: &MemberId) {
    let state = tx.state();
    let held: std::collections::HashSet<SpaceNumber> = (state
        .find::<ReservedKind>(&RESERVED_BY, &Key::new(member.as_str())))
    .map(|reserved| reserved.number)
    .collect();
    for kept in kept_for_member(&state, member) {
        if kept
            .reserved()
            .is_some_and(|reserved| !held.contains(&reserved))
        {
            forget_kept(tx, kept.number);
        }
    }
}

/// The new number the hub keeps for the space `id`, if it renumbers it.
fn renumbering(state: &State, id: &SpaceId) -> Option<SpaceNumber> {
    kept_for_space(state, id)
}

/// The number the hub keeps for the space `id`, if any.
pub(super) fn kept_for_space(state: &State, id: &SpaceId) -> Option<SpaceNumber> {
    let mut kept = state.find::<NumberKind>(&FOR_SPACE, &Key::new(id.as_str()));
    kept.next().map(|kept| kept.number)
}

/// The spare numbers the hub keeps for `member`, smallest first.
fn spares(state: &State, member: &MemberId) -> Vec<SpaceNumber> {
    let mut spares: Vec<SpaceNumber> = (kept_for_member(state, member).into_iter())
        .filter(|kept| kept.kept_for.is_none())
        .map(|kept| kept.number)
        .collect();
    spares.sort();
    spares
}

/// The spaces of `member` the hub renumbers, each with its new number.
fn renumbered(state: &State, member: &MemberId) -> Vec<Renumbering> {
    let mut renumbered: Vec<Renumbering> = (kept_for_member(state, member).into_iter())
        .filter_map(|kept| {
            Some(Renumbering {
                space: kept.space_id()?.clone(),
                number: kept.number,
            })
        })
        .collect();
    renumbered.sort_by_key(|renumbering| renumbering.number);
    renumbered
}

/// The numbers `member` holds without a space that the hub renumbers, each
/// with its new number.
fn renumbered_reserved(state: &State, member: &MemberId) -> Vec<ReservedRenumbering> {
    let mut renumbered: Vec<ReservedRenumbering> = (kept_for_member(state, member).into_iter())
        .filter_map(|kept| {
            Some(ReservedRenumbering {
                from: kept.reserved()?,
                to: kept.number,
            })
        })
        .collect();
    renumbered.sort_by_key(|renumbering| renumbering.from);
    renumbered
}

mod holders;
#[cfg(test)]
mod tests;
