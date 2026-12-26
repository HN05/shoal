//! What the hub holds for a space goes to the machine that has the space
//! when it goes, so no way the space changes machine leaves it behind.
use std::collections::BTreeSet;

use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::watches::Interest;
use shoal_store::{Key, State};

use super::{BY_SPACE, Bound, HeldKind, StoredHeld};
use crate::directory::{records, space_claims, stored::ListingKind};
use crate::operations::MachineOperations;
use crate::packages::handovers::claims;
use crate::{Hub, daemon::Daemon, log};

/// Where the hub's records place a space.
#[derive(Debug, Default)]
struct Whereabouts {
    /// The machine that claimed the space, as a restore, a hand-over or a
    /// takeover does before that machine reports it.
    claimant: Option<MemberId>,
    /// The machine that last reported the space as its own.
    holder: Option<MemberId>,
    /// Whether the holder gave the space up in a hand-over or a takeover,
    /// so it is about to retire its copy or waits for the machine that
    /// continues it.
    given_up: bool,
}

/// No machine has a space while it waits for one to continue it, as in
/// the pool. A machine that gives a space up lists it until another claims
/// it, so a space no machine lists or claims has ended, and its call goes
/// to `sent_to`.
fn machine(whereabouts: &Whereabouts, sent_to: &MemberId) -> Option<MemberId> {
    let Whereabouts {
        claimant,
        holder,
        given_up,
    } = whereabouts;
    match (claimant, holder) {
        (Some(claimant), _) => Some(claimant.clone()),
        (None, Some(holder)) => (!given_up).then(|| holder.clone()),
        (None, None) => Some(sent_to.clone()),
    }
}

fn whereabouts(state: &State, id: &SpaceId) -> Result<Whereabouts> {
    let holder = records::holder(state, id);
    let given_up = match &holder {
        Some(holder) => claims::given_up_by(state, id, holder)?,
        None => false,
    };
    Ok(Whereabouts {
        claimant: space_claims::claimant(state, id),
        holder,
        given_up,
    })
}

pub(super) fn waits_for(state: &State, to: &Bound) -> Result<Option<MemberId>> {
    match to {
        Bound::Machine(machine) | Bound::Delivering(machine) => Ok(Some(machine.clone())),
        Bound::Space { space, sent_to } => Ok(machine(&whereabouts(state, space)?, sent_to)),
    }
}

/// What is held for spaces that goes to `member` now.
pub(super) fn held_for_spaces_of(state: &State, member: &MemberId) -> Result<Vec<StoredHeld>> {
    let held = space_calls(state)?.into_iter();
    let to_member = held.filter(|(_, machine)| machine.as_ref() == Some(member));
    Ok(to_member.map(|(held, _)| held).collect())
}

fn followed_machines(state: &State) -> Result<BTreeSet<MemberId>> {
    let held = space_calls(state)?.into_iter();
    Ok(held.filter_map(|(_, machine)| machine).collect())
}

/// Each call held for a space, with the machine it goes to now.
fn space_calls(state: &State) -> Result<Vec<(StoredHeld, Option<MemberId>)>> {
    let spaces: BTreeSet<SpaceId> = (state.all::<HeldKind>())
        .filter_map(|held| match &held.to {
            Bound::Space { space, .. } => Some(space.clone()),
            Bound::Machine(_) | Bound::Delivering(_) => None,
        })
        .collect();
    let mut calls = Vec::new();
    for space in spaces {
        let whereabouts = whereabouts(state, &space)?;
        for held in state.find::<HeldKind>(&BY_SPACE, &Key::new(space.as_str())) {
            let Bound::Space { sent_to, .. } = &held.to else {
                continue;
            };
            calls.push((held.clone(), machine(&whereabouts, sent_to)));
        }
    }
    Ok(calls)
}

impl Hub {
    /// Wake the delivery to each machine a space with held calls moved
    /// to, whichever way it moved.
    pub(crate) async fn keep_following_spaces(&self, daemon: &dyn Daemon) {
        let mut moved = self.store.watch_records([
            Interest::all::<ListingKind>(),
            Interest::all::<space_claims::SpaceClaimKind>(),
            Interest::all::<MachineOperations>(),
        ]);
        loop {
            moved.changed().await;
            if !self.is_hub(daemon) {
                continue;
            }
            let machines = followed_machines(&self.store.state());
            let machines = machines.inspect_err(|error| {
                log!("hub: could not follow the spaces it holds calls for: {error:#}");
            });
            for machine in machines.iter().flatten() {
                self.wake_delivery(machine);
            }
        }
    }
}

#[cfg(test)]
mod tests;
