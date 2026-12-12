//! The hub's records of its machines' spaces: one owner per space ID, and
//! the copies other machines report under it.
use std::collections::HashSet;

use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::directory::{
    Conflict, Keeps, Kept, KeptRemoved, Listed, Report, SpaceSummary,
};
use shoal_store::kinds::{Index, Kind as _, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::{
    super::members,
    numbers, repositories,
    space_claims::{claimed_by, take_claim},
    stored::{
        COPIES_OF, COPIES_ON, CopyKind, CopyWriter, LISTED_UNDER, ListingKind, ListingWriter,
        Stored, StoredCopy, StoredListing, copy_key,
    },
};
use crate::members::record::HubMemberKind;
use crate::{log, time::UnixTime};

shoal_store::stored_record! {
    /// What a machine keeps of a removed space, which a restore lists
    /// again.
    pub(crate) KeptRemovedKind(StoredKept) kind hub_kept_removed {
        const REFERENCES: &'static [Reference<StoredKept>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |kept| Some(Key::new(kept.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<StoredKept>] = &[KEPT_BY_MEMBER];

        fn key(kept: &StoredKept) -> Key {
            let (space, member) = (kept.space_id.as_str(), kept.member_id.as_str());
            Key::of(&[space, member, kept.keeps.as_str()])
        }
    }
    schema = crate::SCHEMA;
    writer = KeptRemovedWriter;
    samples = tests::kept_removed_samples();
}

/// What each machine keeps of removed spaces.
const KEPT_BY_MEMBER: Index<StoredKept> = Index {
    name: "by_member",
    key: |kept| Some(Key::new(kept.member_id.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredKept {
    space_id: SpaceId,
    member_id: MemberId,
    keeps: Keeps,
}

/// Apply `member`'s `report`, and the conflicts it newly raised: the space
/// IDs it reported that another machine owns. A member the hub revoked
/// meanwhile, whose spaces left the directory, is refused.
pub(super) fn apply(tx: &Write<'_>, member: &MemberId, report: Report) -> Result<Vec<Conflict>> {
    ensure_admitted(&tx.state(), member)?;
    let (changed, removed) = match report {
        Report::Whole(spaces) => {
            let reported: HashSet<&SpaceId> = spaces.iter().map(|space| &space.id).collect();
            let gone = (held(&tx.state(), member).into_iter())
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
    super::space_claims::forget(tx, member)?;
    keep(tx, member, &KeptRemoved::default())?;
    numbers::forget(tx, member)?;
    repositories::forget(tx, member)?;
    for space in held(&tx.state(), member) {
        release(tx, member, &space)?;
    }
    Ok(())
}

/// The spaces the directory lists, as the store keeps them.
pub(crate) fn listed_spaces(state: &State) -> Vec<Listed> {
    read(state).0
}

/// Every space in the directory, by machine and number, and every copy
/// the directory leaves out.
pub(super) fn read(state: &State) -> (Vec<Listed>, Vec<Conflict>) {
    let mut spaces = Vec::new();
    for listing in state.all::<ListingKind>() {
        let (machine, id) = (&listing.member_id, &listing.space_id);
        // The machine's next report replaces one this release no longer reads.
        let space = match listing.stored().summary(id) {
            Ok(space) => space,
            Err(error) => {
                log!("hub: left out space {id} of {machine}: {error:#}");
                continue;
            }
        };
        spaces.push(Listed {
            machine: machine.clone(),
            space,
            reported_at: listing.reported_at,
        });
    }
    spaces.sort_by(|a, b| (a.space.number, &a.machine).cmp(&(b.space.number, &b.machine)));
    (spaces, conflicts(state))
}

/// Record that `member` keeps what `kept` lists of removed spaces, and
/// nothing of others.
pub(super) fn keep(tx: &Write<'_>, member: &MemberId, kept: &KeptRemoved) -> Result<()> {
    let state = tx.state();
    for old in state.find::<KeptRemovedKind>(&KEPT_BY_MEMBER, &Key::new(member.as_str())) {
        tx.remove(&KeptRemovedWriter::new(), &KeptRemovedKind::key(old));
    }
    for keeps in Keeps::ALL {
        for space in kept.of(*keeps) {
            let kept = StoredKept {
                space_id: space.clone(),
                member_id: member.clone(),
                keeps: *keeps,
            };
            tx.put(&KeptRemovedWriter::new(), kept);
        }
    }
    Ok(())
}

/// Every removed space a machine keeps something of, with that machine
/// and what it keeps.
pub(super) fn kept(state: &State) -> Vec<Kept> {
    let mut kept: Vec<Kept> = (state.all::<KeptRemovedKind>())
        .map(|kept| Kept {
            space: kept.space_id.clone(),
            machine: kept.member_id.clone(),
            keeps: kept.keeps,
        })
        .collect();
    kept.sort_by(|a, b| {
        let key = |kept: &Kept| {
            (
                kept.space.clone(),
                kept.machine.clone(),
                kept.keeps.as_str(),
            )
        };
        key(a).cmp(&key(b))
    });
    kept
}

/// The listing of the space `id`, if any machine reported it.
fn listing<'s>(state: &'s State, id: &SpaceId) -> Option<&'s StoredListing> {
    state.get::<ListingKind>(&Key::new(id.as_str()))
}

/// Whether any machine reported the space `id`.
pub(super) fn is_listed(state: &State, id: &SpaceId) -> bool {
    listing(state, id).is_some()
}

/// The machine that owns the space `id`, if any reported it.
pub(crate) fn owner(state: &State, id: &SpaceId) -> Option<MemberId> {
    listing(state, id).map(|listing| listing.member_id.clone())
}

/// The machine that has the space `id`: its owner, unless that machine
/// last reported it [moved away](listed_moved_away).
pub(crate) fn holder(state: &State, id: &SpaceId) -> Option<MemberId> {
    owner(state, id).filter(|_| !listed_moved_away(state, id))
}

/// The spaces the directory lists under `member`.
pub(crate) fn listed_under(state: &State, member: &MemberId) -> Vec<SpaceId> {
    (state.find::<ListingKind>(&LISTED_UNDER, &Key::new(member.as_str())))
        .map(|listing| listing.space_id.clone())
        .collect()
}

/// The IDs of the spaces `member` reported, owned or copies.
fn held(state: &State, member: &MemberId) -> Vec<SpaceId> {
    let copies = (state.find::<CopyKind>(&COPIES_ON, &Key::new(member.as_str())))
        .map(|copy| copy.space_id.clone());
    let held: HashSet<SpaceId> = listed_under(state, member)
        .into_iter()
        .chain(copies)
        .collect();
    held.into_iter().collect()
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
    match owner(&tx.state(), &space.id) {
        Some(owner) if &owner != member && take_claim(tx, &space.id, member)? => {
            hand_over(tx, &space.id, now)?;
            own(tx, member, &space.id, &summary, now)?;
            Ok(None)
        }
        Some(owner) if &owner != member => {
            // A copy taken over from the machine conflicts with nothing,
            // as that machine retires it.
            let new = copy(&tx.state(), &space.id, member).is_none()
                && !crate::packages::handovers::claims::taken_over_from(
                    &tx.state(),
                    &space.id,
                    member,
                )?;
            keep_copy(tx, member, &space.id, &summary, now)?;
            Ok(new.then(|| Conflict {
                space: space.id.clone(),
                name: space.name.clone(),
                owner,
                copy: member.clone(),
                since: now,
            }))
        }
        None if handed_over(&tx.state(), &space.id, member)
            && !claimed_by(&tx.state(), &space.id, member) =>
        {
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
/// `now` unless it was before, keeping whether it was handed over.
fn keep_copy(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    summary: &Stored,
    now: UnixTime,
) -> Result<()> {
    let state = tx.state();
    let before = copy(&state, id, member);
    let copy = StoredCopy {
        space_id: id.clone(),
        member_id: member.clone(),
        number: summary.number,
        summary: summary.summary.clone(),
        since: before.map_or(now, |before| before.since),
        handed_over: before.is_some_and(|before| before.handed_over),
    };
    tx.put(&CopyWriter::new(), copy);
    Ok(())
}

/// `member`'s copy of the space `id`, while it keeps one.
fn copy<'s>(state: &'s State, id: &SpaceId, member: &MemberId) -> Option<&'s StoredCopy> {
    state.get::<CopyKind>(&copy_key(id, member))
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
    drop_copy(tx, member, id);
    let listing = StoredListing {
        space_id: id.clone(),
        member_id: member.clone(),
        number: summary.number,
        summary: summary.summary.clone(),
        reported_at: now,
    };
    write_listing(tx, id, member, listing)?;
    numbers::settle(tx, member, id)
}

/// List `member`'s space `id` as `listing`, in place of whichever machine
/// the directory listed it under, whose package of it goes.
fn write_listing(
    tx: &Write<'_>,
    id: &SpaceId,
    member: &MemberId,
    listing: StoredListing,
) -> Result<()> {
    tx.put(&ListingWriter::new(), listing);
    crate::packages::listed(tx, id, Some(member)).map(drop)
}

/// The machine that owns the space `id`, as `asker` sees it: none while
/// `asker` claims it.
pub(super) fn owner_seen_by(state: &State, id: &SpaceId, asker: &MemberId) -> Option<MemberId> {
    match claimed_by(state, id, asker) {
        true => None,
        false => owner(state, id),
    }
}

/// Whether the machine the directory lists the space `id` under last
/// reported it [moved away](shoal_protocol::space_state::Presence::moved_away).
/// A summary another release kept counts as staying.
pub(super) fn listed_moved_away(state: &State, id: &SpaceId) -> bool {
    let Some(listing) = listing(state, id) else {
        return false;
    };
    match listing.stored().summary(id) {
        Ok(space) => space.moved_away(),
        Err(error) => {
            log!(
                "hub: read space {id} of {} as staying: {error:#}",
                listing.member_id
            );
            false
        }
    }
}

/// Keep the owner's space `id` as a copy its machine retires, as the
/// machine that claimed it takes the ID over; the copy goes once its space
/// ends there, and never takes the ID back.
fn hand_over(tx: &Write<'_>, id: &SpaceId, now: UnixTime) -> Result<()> {
    let state = tx.state();
    let Some(listing) = listing(&state, id) else {
        return Ok(());
    };
    let owner = &listing.member_id;
    let since = copy(&state, id, owner).map_or(now, |copy| copy.since);
    let copy = StoredCopy {
        space_id: id.clone(),
        member_id: owner.clone(),
        number: listing.number,
        summary: listing.summary.clone(),
        since,
        handed_over: true,
    };
    tx.put(&CopyWriter::new(), copy);
    Ok(())
}

/// Whether `member` keeps a copy of the space `id` it handed over.
fn handed_over(state: &State, id: &SpaceId, member: &MemberId) -> bool {
    copy(state, id, member).is_some_and(|copy| copy.handed_over)
}

/// Drop `member`'s space `id`, owned or a copy; the earliest copy of one it
/// owned takes its place.
fn release(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    numbers::release(tx, member, id)?;
    drop_copy(tx, member, id);
    if disown(tx, member, id)? {
        promote_earliest_copy(tx, id)?;
    }
    Ok(())
}

/// Drop the space `id`, with `member`'s package of it, from the directory
/// if `member` owns it, and whether it did.
fn disown(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<bool> {
    if owner(&tx.state(), id).as_ref() != Some(member) {
        return Ok(false);
    }
    crate::packages::listed(tx, id, None)?;
    tx.remove(&ListingWriter::new(), &Key::new(id.as_str()));
    Ok(true)
}

/// Drop `member`'s copy of the space `id`, if it kept one.
fn drop_copy(tx: &Write<'_>, member: &MemberId, id: &SpaceId) {
    tx.remove(&CopyWriter::new(), &copy_key(id, member));
}

/// Make the earliest copy of the space `id`, which no machine owns now, the
/// owner's. A copy its machine handed over does not count, since that
/// machine retires it.
fn promote_earliest_copy(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    if let Some((copy, since, summary)) = earliest(copies_kept(&tx.state(), id)) {
        drop_copy(tx, &copy, id);
        own(tx, &copy, id, &summary, since)?;
    }
    Ok(())
}

/// The copies of the space `id` but those handed over, each with its
/// machine and since when that machine reported it.
fn copies_kept(state: &State, id: &SpaceId) -> Vec<(MemberId, UnixTime, Stored)> {
    (state.find::<CopyKind>(&COPIES_OF, &Key::new(id.as_str())))
        .filter(|copy| !copy.handed_over)
        .map(|copy| (copy.member_id.clone(), copy.since, copy.stored()))
        .collect()
}

/// The copy whose machine reported it first, by machine ID among those that
/// reported at once.
fn earliest<T>(copies: Vec<(MemberId, UnixTime, T)>) -> Option<(MemberId, UnixTime, T)> {
    (copies.into_iter()).min_by(|(a, a_since, _), (b, b_since, _)| (a_since, a).cmp(&(b_since, b)))
}

/// Every copy the directory leaves out but one handed over, which its
/// machine retires, with the machine that owns its ID.
fn conflicts(state: &State) -> Vec<Conflict> {
    let mut conflicts = Vec::new();
    for (since, space, (copy, stored, owner)) in oldest_first(conflicting_copies(state)) {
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
    conflicts
}

/// A copy's machine and summary, with the machine that owns its space's ID.
type Conflicting = (MemberId, Stored, MemberId);

/// Each copy but one handed over of a space another machine owns, with
/// since when its machine reported it and the space's ID.
fn conflicting_copies(state: &State) -> Vec<(UnixTime, SpaceId, Conflicting)> {
    (state.all::<CopyKind>())
        .filter(|copy| !copy.handed_over)
        .filter_map(|copy| {
            let owner = owner(state, &copy.space_id)?;
            let conflicting = (copy.member_id.clone(), copy.stored(), owner);
            Some((copy.since, copy.space_id.clone(), conflicting))
        })
        .collect()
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
        space_id: id.clone(),
        member_id: member.clone(),
        number,
        summary: crate::kept_messages::keep(fields)?,
        reported_at: UnixTime::from_seconds(0),
    };
    tx.put(&ListingWriter::new(), listing);
    Ok(())
}

/// Refuse what `member` records once the hub revoked it, in the
/// transaction that records it, so nothing of it outlasts the revocation.
pub(super) fn ensure_admitted(state: &State, member: &MemberId) -> Result<()> {
    anyhow::ensure!(
        members::admitted(state, member),
        "the hub revoked this machine's credential"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
