//! Which machine each space was taken over from, out of the package the
//! hub keeps of it while that machine is offline.
use anyhow::{Result, anyhow, bail, ensure};
use rusqlite::Connection;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::Write;

use super::owner;
use crate::packages::handovers::{
    decide::{ClaimRefused, Event, decide_claim},
    records::{self as handovers, HandoverState},
};
use crate::{members, time::UnixTime};

/// The machine the directory lists the space `id` under and when it built
/// the package the hub keeps of it, if it sent one.
pub(crate) fn owners_package(
    tx: &Connection,
    id: &SpaceId,
) -> Result<Option<(MemberId, UnixTime)>> {
    let Some(owner) = owner(tx, id)? else {
        return Ok(None);
    };
    let built_at = crate::packages::built_at_of(tx, id, &owner)?;
    Ok(built_at.map(|built_at| (owner, built_at)))
}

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
) -> Result<()> {
    let Some((owner, _)) = owners_package(tx, id)? else {
        bail!("the hub keeps no package of space {id} to take it over from");
    };
    ensure!(&owner != claimer, "space {id} is already this machine's");
    let recorded = handovers::of_space(tx, &owner, id)?;
    let standing = recorded.as_ref().map(|recorded| &recorded.standing);
    let connected = connected.holds(tx, &owner)?;
    let step = match decide_claim(id, standing, claimer, connected) {
        Ok(step) => step,
        Err(refused) => return Err(refusal(tx, id, refused)),
    };
    handovers::apply(tx, (&owner, id), recorded.as_ref(), &step)
}

/// Refuse `claimer`'s claim of the space `id`, which takes nothing over,
/// while the hub hands the space over to another machine.
pub(crate) fn ensure_not_handed_elsewhere(
    tx: &Connection,
    id: &SpaceId,
    claimer: &MemberId,
) -> Result<()> {
    let Some(owner) = owner(tx, id)? else {
        return Ok(());
    };
    let recorded = handovers::of_space(tx, &owner, id)?;
    let standing = recorded.as_ref().map(|recorded| &recorded.standing);
    match decide_claim(id, standing, claimer, false) {
        Err(refused @ ClaimRefused::HandedTo(_)) => Err(refusal(tx, id, refused)),
        _ => Ok(()),
    }
}

/// Why the claim of the space `id` is refused, as the user reads it.
fn refusal(tx: &Connection, id: &SpaceId, refused: ClaimRefused) -> anyhow::Error {
    let space = match super::shown(tx, id) {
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
pub(crate) fn taken_from(tx: &Connection, member: &MemberId) -> Result<Vec<SpaceId>> {
    let handed = handovers::of_member(tx, member)?.into_iter();
    Ok(
        (handed.filter(|recorded| recorded.standing.state == HandoverState::Claimed))
            .map(|recorded| recorded.standing.handover.space)
            .collect(),
    )
}

/// Whether `member` claimed the space `id`, or the directory lists the
/// space under it once its claim's import reported it.
pub(crate) fn taken_by(tx: &Connection, id: &SpaceId, member: &MemberId) -> Result<bool> {
    Ok(owner(tx, id)?.as_ref() == Some(member) || super::records::claimed_by(tx, id, member)?)
}

/// The machine other than `member` that claimed the space `id`, or that
/// the directory lists it under once its claim's import reported it.
pub(crate) fn taken_elsewhere(
    tx: &Connection,
    id: &SpaceId,
    member: &MemberId,
) -> Result<Option<MemberId>> {
    let owner = owner(tx, id)?.filter(|owner| owner != member);
    match owner {
        Some(owner) => Ok(Some(owner)),
        None => Ok(super::records::claimant(tx, id)?.filter(|claimant| claimant != member)),
    }
}

/// Whether another machine took the space `id` over from `member`, which
/// has yet to retire its copy.
pub(crate) fn taken_over_from(tx: &Connection, id: &SpaceId, member: &MemberId) -> Result<bool> {
    let recorded = handovers::of_space(tx, member, id)?;
    Ok(recorded.is_some_and(|recorded| recorded.standing.state == HandoverState::Claimed))
}

/// Forget the spaces `member` handed over or that were taken over from it,
/// as once the hub revoked it.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    for recorded in handovers::of_member(tx, member)? {
        let space = recorded.standing.handover.space;
        handovers::change(tx, (member, &space), Event::Revoked)?;
    }
    Ok(())
}
