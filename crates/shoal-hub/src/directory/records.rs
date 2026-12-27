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
    worktrees,
};
use crate::follow_ups::FollowUps;
use crate::members::record::HubMemberKind;
use crate::{log, time::UnixTime};

shoal_store::stored_record! {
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

/// A member the hub revoked
/// meanwhile, whose spaces left the directory, is refused.
pub(super) fn apply(
    tx: &Write<'_>,
    member: &MemberId,
    report: Report,
) -> Result<(Vec<Conflict>, FollowUps)> {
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
    let (mut conflicts, mut follow_ups) = (Vec::new(), FollowUps::default());
    for space in &changed {
        let (conflict, recorded) = record(tx, member, space, now)?;
        conflicts.extend(conflict);
        follow_ups = follow_ups.and(recorded);
    }
    Ok((conflicts, follow_ups))
}

pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    super::space_claims::forget(tx, member)?;
    keep(tx, member, &KeptRemoved::default());
    numbers::forget(tx, member)?;
    repositories::forget(tx, member)?;
    worktrees::forget(tx, member);
    for space in held(&tx.state(), member) {
        release(tx, member, &space)?;
    }
    Ok(())
}

pub(crate) fn listed_spaces(state: &State) -> Vec<Listed> {
    read(state).0
}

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

pub(super) fn invalidate_completion(tx: &Write<'_>, id: &SpaceId) {
    let state = tx.state();
    for row in state
        .all::<KeptRemovedKind>()
        .filter(|row| row.keeps == Keeps::Completion && &row.space_id == id)
    {
        tx.remove(&KeptRemovedWriter::new(), &KeptRemovedKind::key(row));
    }
}

pub(super) fn keep(tx: &Write<'_>, member: &MemberId, kept: &KeptRemoved) -> Vec<SpaceId> {
    let state = tx.state();
    let accepted: Vec<_> = kept
        .restored
        .iter()
        .filter(|id| super::restore_claims::can_claim(&state, member, id))
        .cloned()
        .collect();
    for id in &accepted {
        super::completion_owners::transfer(tx, id, member);
    }
    replace_kept(tx, member, kept, &accepted);
    accepted
}

fn replace_kept(tx: &Write<'_>, member: &MemberId, kept: &KeptRemoved, accepted: &[SpaceId]) {
    let state = tx.state();
    let mut previous: HashSet<_> = state
        .find::<KeptRemovedKind>(&KEPT_BY_MEMBER, &Key::new(member.as_str()))
        .map(KeptRemovedKind::key)
        .collect();
    for keeps in Keeps::ALL {
        for space in kept.of(*keeps) {
            if *keeps == Keeps::PendingRestore && accepted.contains(space) {
                continue;
            }
            if *keeps == Keeps::Completion
                && !super::completion_owners::accepts(&state, space, member)
            {
                continue;
            }
            let kept = StoredKept {
                space_id: space.clone(),
                member_id: member.clone(),
                keeps: *keeps,
            };
            if !previous.remove(&KeptRemovedKind::key(&kept)) {
                tx.put(&KeptRemovedWriter::new(), kept);
            }
        }
    }
    for stale in previous {
        tx.remove(&KeptRemovedWriter::new(), &stale);
    }
}

fn visible_removals(state: &State) -> impl Iterator<Item = &StoredKept> {
    let pending: HashSet<_> = state
        .all::<KeptRemovedKind>()
        .filter(|row| row.keeps == Keeps::PendingRestore)
        .map(|row| &row.space_id)
        .collect();
    state
        .all::<KeptRemovedKind>()
        .filter(move |row| match row.keeps {
            Keeps::PendingRestore => false,
            Keeps::Completion => !pending.contains(&row.space_id),
            Keeps::Files | Keeps::Record => true,
        })
}

pub(crate) fn completed_removal(state: &State, space: &SpaceId) -> bool {
    visible_removals(state).any(|row| row.keeps == Keeps::Completion && row.space_id == *space)
}

pub(super) fn kept(state: &State) -> Vec<Kept> {
    let mut kept: Vec<Kept> = visible_removals(state)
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

fn listing<'s>(state: &'s State, id: &SpaceId) -> Option<&'s StoredListing> {
    state.get::<ListingKind>(&Key::new(id.as_str()))
}

pub(super) fn is_listed(state: &State, id: &SpaceId) -> bool {
    listing(state, id).is_some()
}

pub(crate) fn owner(state: &State, id: &SpaceId) -> Option<MemberId> {
    listing(state, id).map(|listing| listing.member_id.clone())
}

pub(crate) fn holder(state: &State, id: &SpaceId) -> Option<MemberId> {
    owner(state, id).filter(|_| !listed_moved_away(state, id))
}

pub(crate) fn listed_under(state: &State, member: &MemberId) -> Vec<SpaceId> {
    (state.find::<ListingKind>(&LISTED_UNDER, &Key::new(member.as_str())))
        .map(|listing| listing.space_id.clone())
        .collect()
}

fn held(state: &State, member: &MemberId) -> Vec<SpaceId> {
    let copies = (state.find::<CopyKind>(&COPIES_ON, &Key::new(member.as_str())))
        .map(|copy| copy.space_id.clone());
    let held: HashSet<SpaceId> = listed_under(state, member)
        .into_iter()
        .chain(copies)
        .collect();
    held.into_iter().collect()
}

/// A copy `member` handed over stays a copy until its space ends there, even
/// once the machine that took it over ended its own.
fn record(
    tx: &Write<'_>,
    member: &MemberId,
    space: &SpaceSummary,
    now: UnixTime,
) -> Result<(Option<Conflict>, FollowUps)> {
    let summary = Stored::of(space).context("write a space summary")?;
    match owner(&tx.state(), &space.id) {
        Some(owner) if &owner != member && claimed_by(&tx.state(), &space.id, member) => {
            let returned = spend_claim(tx, member, &space.id)?;
            hand_over(tx, &space.id, now)?;
            own(tx, member, &space.id, &summary, now)?;
            Ok((None, returned))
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
            let conflict = new.then(|| Conflict {
                space: space.id.clone(),
                name: space.name.clone(),
                owner,
                copy: member.clone(),
                since: now,
            });
            Ok((conflict, FollowUps::default()))
        }
        None if handed_over(&tx.state(), &space.id, member)
            && !claimed_by(&tx.state(), &space.id, member) =>
        {
            keep_copy(tx, member, &space.id, &summary, now)?;
            Ok((None, FollowUps::default()))
        }
        // A claim is spent once its machine owns the space, however it
        // came to: the machine it moved from may have ended it first.
        previous => {
            if previous.is_none()
                && super::completion_owners::restored_offline(&tx.state(), &space.id, member)
            {
                super::completion_owners::transfer(tx, &space.id, member);
            }
            let returned = spend_claim(tx, member, &space.id)?;
            own(tx, member, &space.id, &summary, now)?;
            Ok((None, returned))
        }
    }
}

/// A machine that claimed a space taken over from it took it back, so it no
/// longer retires it.
fn spend_claim(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<FollowUps> {
    match take_claim(tx, id, member)? {
        true => crate::packages::handovers::claims::record_return(tx, member, id),
        false => Ok(FollowUps::default()),
    }
}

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

fn copy<'s>(state: &'s State, id: &SpaceId, member: &MemberId) -> Option<&'s StoredCopy> {
    state.get::<CopyKind>(&copy_key(id, member))
}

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

fn write_listing(
    tx: &Write<'_>,
    id: &SpaceId,
    member: &MemberId,
    listing: StoredListing,
) -> Result<()> {
    tx.put(&ListingWriter::new(), listing);
    crate::packages::listed(tx, id, Some(member)).map(drop)
}

pub(crate) fn owner_seen_by(state: &State, id: &SpaceId, asker: &MemberId) -> Option<MemberId> {
    match claimed_by(state, id, asker) {
        true => None,
        false => owner(state, id),
    }
}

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

fn handed_over(state: &State, id: &SpaceId, member: &MemberId) -> bool {
    copy(state, id, member).is_some_and(|copy| copy.handed_over)
}

fn release(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    numbers::release(tx, member, id)?;
    drop_copy(tx, member, id);
    if disown(tx, member, id)? {
        promote_earliest_copy(tx, id)?;
    }
    Ok(())
}

fn disown(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<bool> {
    if owner(&tx.state(), id).as_ref() != Some(member) {
        return Ok(false);
    }
    crate::packages::listed(tx, id, None)?;
    tx.remove(&ListingWriter::new(), &Key::new(id.as_str()));
    Ok(true)
}

fn drop_copy(tx: &Write<'_>, member: &MemberId, id: &SpaceId) {
    tx.remove(&CopyWriter::new(), &copy_key(id, member));
}

/// A copy its machine handed over does not count, since that
/// machine retires it.
fn promote_earliest_copy(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    if let Some((copy, since, summary)) = earliest(copies_kept(&tx.state(), id)) {
        super::completion_owners::transfer(tx, id, &copy);
        own(tx, &copy, id, &summary, since)?;
    }
    Ok(())
}

fn copies_kept(state: &State, id: &SpaceId) -> Vec<(MemberId, UnixTime, Stored)> {
    (state.find::<CopyKind>(&COPIES_OF, &Key::new(id.as_str())))
        .filter(|copy| !copy.handed_over)
        .map(|copy| (copy.member_id.clone(), copy.since, copy.stored()))
        .collect()
}

fn earliest<T>(copies: Vec<(MemberId, UnixTime, T)>) -> Option<(MemberId, UnixTime, T)> {
    (copies.into_iter()).min_by(|(a, a_since, _), (b, b_since, _)| (a_since, a).cmp(&(b_since, b)))
}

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

type Conflicting = (MemberId, Stored, MemberId);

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

fn oldest_first<T>(mut copies: Vec<(UnixTime, SpaceId, T)>) -> Vec<(UnixTime, SpaceId, T)> {
    copies.sort_by(|(a_since, a, _), (b_since, b, _)| (a_since, a).cmp(&(b_since, b)));
    copies
}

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

/// Checked in the transaction that records, so nothing of it outlasts the revocation.
pub(super) fn ensure_admitted(state: &State, member: &MemberId) -> Result<()> {
    anyhow::ensure!(
        members::admitted(state, member),
        "the hub revoked this machine's credential"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
