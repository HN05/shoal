//! The claims that take a space over from the hub's package, which the
//! hand-over of the space from the machine it leaves allows or refuses, and
//! that machine's retirement of the copies taken over from it.
use std::collections::HashSet;

use anyhow::{Result, anyhow, bail, ensure};
use rusqlite::Connection;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::{Read, State, Write};

use super::decide::{ClaimRefused, Event, decide_claim};
use super::records::{self as handovers, HandoverState};
use crate::directory::{self, takeovers};
use crate::follow_ups::FollowUps;
use crate::members;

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
/// hub's package, as a hand-over of the machine the directory lists it
/// under, which then retires its copy. Refused unless that machine is
/// another than `claimer` and not `connected`, or it handed the space over
/// to `claimer`, and while the hub hands it over to another machine. A link
/// that opens records itself before it retires the spaces taken over, so
/// either this sees it or it sees this.
pub(crate) fn record_takeover(
    tx: &Write<'_>,
    id: &SpaceId,
    claimer: &MemberId,
    connected: Connected<'_>,
) -> Result<FollowUps> {
    let Some((owner, _)) = takeovers::owners_package(&tx.read(), id)? else {
        bail!("the hub keeps no package of space {id} to take it over from");
    };
    ensure!(&owner != claimer, "space {id} is already this machine's");
    let recorded = handovers::of_space(&tx.state(), &owner, id)?;
    let standing = recorded.as_ref().map(|recorded| &recorded.standing);
    let connected = connected.holds(tx, &owner)?;
    let step = match decide_claim(id, standing, claimer, connected) {
        Ok(step) => step,
        Err(refused) => return Err(refusal(tx, id, refused)),
    };
    handovers::apply(tx, (&owner, id), recorded.as_ref(), &step)
}

/// Record that `member` reported each of the spaces `reported` that the
/// directory now lists under it: the import of each that it claimed as the
/// hub asked ended there, as its answer would say. Written with the
/// listing that drops the hub's package, so the hub asks again after a
/// lost answer only while it keeps the package to import.
pub(crate) fn record_arrivals(
    tx: &Write<'_>,
    member: &MemberId,
    reported: &HashSet<SpaceId>,
) -> Result<FollowUps> {
    let mut follow_ups = FollowUps::default();
    for recorded in handovers::all(&tx.state())? {
        let space = &recorded.standing.handover.space;
        if !reported.contains(space) || directory::owner(tx, space)?.as_ref() != Some(member) {
            continue;
        }
        let arrived = Event::Arrived { on: member.clone() };
        let (_, arrival) = handovers::change(tx, (&recorded.from, space), arrived)?;
        follow_ups = follow_ups.and(arrival);
    }
    Ok(follow_ups)
}

/// Refuse `claimer`'s claim of the space `id`, which takes nothing over,
/// while the hub hands the space over to another machine.
pub(crate) fn ensure_not_handed_elsewhere(
    read: &Read<'_>,
    id: &SpaceId,
    claimer: &MemberId,
) -> Result<()> {
    let Some(owner) = directory::owner(read, id)? else {
        return Ok(());
    };
    let recorded = handovers::of_space(read.state(), &owner, id)?;
    let standing = recorded.as_ref().map(|recorded| &recorded.standing);
    match decide_claim(id, standing, claimer, false) {
        Err(refused @ ClaimRefused::HandedTo(_)) => Err(refusal(read, id, refused)),
        _ => Ok(()),
    }
}

/// Why the claim of the space `id` is refused, as the user reads it.
fn refusal(tx: &Connection, id: &SpaceId, refused: ClaimRefused) -> anyhow::Error {
    let space = match directory::shown(tx, id) {
        Ok(space) => space.to_string(),
        Err(_) => id.to_string(),
    };
    match refused {
        ClaimRefused::HandedTo(to) => {
            anyhow!("the hub hands space {space} over to machine {to}, which claims it")
        }
        ClaimRefused::Connected => anyhow!(
            "the machine of space {space} is connected again, so the space stays there; shoal move {space} --machine moves it"
        ),
    }
}

/// The spaces other machines took over from `member`, which it has yet
/// to retire.
pub(crate) fn taken_from(state: &State, member: &MemberId) -> Result<Vec<SpaceId>> {
    let handed = handovers::of_member(state, member)?.into_iter();
    Ok(
        (handed.filter(|recorded| recorded.standing.state == HandoverState::Claimed))
            .map(|recorded| recorded.standing.handover.space)
            .collect(),
    )
}

/// Whether another machine took the space `id` over from `member`, which
/// has yet to retire its copy.
pub(crate) fn taken_over_from(state: &State, id: &SpaceId, member: &MemberId) -> Result<bool> {
    let recorded = handovers::of_space(state, member, id)?;
    Ok(recorded.is_some_and(|recorded| recorded.standing.state == HandoverState::Claimed))
}

/// Forget the spaces `member` handed over or that were taken over from it,
/// as once the hub revoked it.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<FollowUps> {
    let mut follow_ups = FollowUps::default();
    for recorded in handovers::of_member(&tx.state(), member)? {
        let space = recorded.standing.handover.space;
        let (_, forgot) = handovers::change(tx, (member, &space), Event::Revoked)?;
        follow_ups = follow_ups.and(forgot);
    }
    Ok(follow_ups)
}
