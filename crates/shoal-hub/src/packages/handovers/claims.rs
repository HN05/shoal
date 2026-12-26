use std::collections::HashSet;

use anyhow::{Result, anyhow, bail, ensure};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::{State, Write};

use super::decide::{self, ClaimRefused, Event, Owed, decide_claim};
use super::records::{self as handovers, HandoverState};
use crate::directory::{self, takeovers};
use crate::follow_ups::FollowUps;
use crate::members;

#[derive(Clone, Copy)]
pub(crate) struct Connected<'a> {
    pub run: &'a str,
    pub own: &'a MemberId,
}

impl Connected<'_> {
    fn holds(&self, state: &State, member: &MemberId) -> bool {
        member == self.own || members::links::is_open(state, member, self.run)
    }
}

/// A link
/// that opens records itself before it retires the spaces taken over, so
/// either this sees it or it sees this.
pub(crate) fn record_takeover(
    tx: &Write<'_>,
    id: &SpaceId,
    claimer: &MemberId,
    connected: Connected<'_>,
    package_sequence: u64,
) -> Result<FollowUps> {
    let Some((owner, _)) = takeovers::owners_package(&tx.state(), id)? else {
        bail!("the hub keeps no package of space {id} to take it over from");
    };
    ensure!(&owner != claimer, "space {id} is already this machine's");
    let recorded = handovers::of_space(&tx.state(), &owner, id)?;
    let standing = recorded.as_ref().map(|recorded| &recorded.standing);
    let connected = connected.holds(&tx.state(), &owner);
    let step = match decide_claim(id, standing, claimer, connected) {
        Ok(step) => step,
        Err(refused) => return Err(refusal(&tx.state(), id, refused)),
    };
    if !matches!(step, decide::Step::Unchanged) {
        crate::notices::ownership::take_over(tx, id, &owner, package_sequence);
    }
    handovers::apply(tx, (&owner, id), recorded.as_ref(), &step)
}

/// Refused while `from` is connected again: a link that opens records
/// itself before it keeps the spaces the hub chose no machine for, so
/// either this write sees the link or the link ends this hand-over. The
/// package the space continues from then outlives `from`'s return, as a
/// hand-over's does, so a machine chosen first still imports it.
pub(crate) fn record_pooled_takeover(
    tx: &Write<'_>,
    (from, id): (&MemberId, &SpaceId),
    connected: Connected<'_>,
) -> Result<FollowUps> {
    let connected = connected.holds(&tx.state(), from);
    let (_, follow_ups) = handovers::change(tx, (from, id), Event::TakenOver { connected })?;
    crate::packages::kept::hold_for_handover(tx, id, from)?;
    Ok(follow_ups)
}

/// Written with the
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
        if !reported.contains(space)
            || directory::owner(&tx.state(), space).as_ref() != Some(member)
        {
            continue;
        }
        let arrived = Event::Arrived { on: member.clone() };
        let (_, arrival) = handovers::change(tx, (&recorded.from, space), arrived)?;
        follow_ups = follow_ups.and(arrival);
    }
    Ok(follow_ups)
}

pub(crate) fn ensure_not_handed_elsewhere(
    state: &State,
    id: &SpaceId,
    claimer: &MemberId,
) -> Result<()> {
    match handed_elsewhere(state, id, claimer)? {
        Some(to) => Err(refusal(state, id, ClaimRefused::HandedTo(to))),
        None => Ok(()),
    }
}

pub(crate) fn handed_elsewhere(
    state: &State,
    id: &SpaceId,
    claimer: &MemberId,
) -> Result<Option<MemberId>> {
    let handovers = handovers::of_space_from_any(state, id)?;
    Ok((handovers.iter())
        .find_map(|recorded| decide::handed_elsewhere(&recorded.standing, claimer))
        .cloned())
}

fn refusal(state: &State, id: &SpaceId, refused: ClaimRefused) -> anyhow::Error {
    let space = directory::shown(state, id).to_string();
    match refused {
        ClaimRefused::HandedTo(to) => {
            anyhow!("the hub hands space {space} over to machine {to}, which claims it")
        }
        ClaimRefused::Connected => anyhow!(
            "the machine of space {space} is connected again, so the space stays there; shoal move {space} --machine moves it"
        ),
    }
}

pub(crate) fn taken_from(state: &State, member: &MemberId) -> Result<Vec<SpaceId>> {
    let handed = handovers::of_member(state, member)?.into_iter();
    Ok(
        (handed.filter(|recorded| recorded.standing.state == HandoverState::Claimed))
            .map(|recorded| recorded.standing.handover.space)
            .collect(),
    )
}

/// Whether `member` still retires a space [`taken_from`] it, ending the
/// takeover once it owes nothing.
pub(crate) fn settle_retirement(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
) -> Result<(bool, FollowUps)> {
    let state = tx.state();
    let claimant = directory::space_claims::claimant(&state, id);
    let listed = directory::owner(&state, id);
    Ok(
        match decide::owed(member, claimant.as_ref(), listed.as_ref()) {
            Owed::Retirement => (true, FollowUps::default()),
            Owed::Report => (false, FollowUps::default()),
            Owed::Nothing => (false, record_return(tx, member, id)?),
        },
    )
}

/// Written with the report that spends `member`'s claim on the space, or
/// once the space is listed under `member` with no claim.
pub(crate) fn record_return(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<FollowUps> {
    let (_, follow_ups) = handovers::change(tx, (member, id), Event::Returned)?;
    Ok(follow_ups)
}

pub(crate) fn taken_over_from(state: &State, id: &SpaceId, member: &MemberId) -> Result<bool> {
    let recorded = handovers::of_space(state, member, id)?;
    Ok(recorded.is_some_and(|recorded| recorded.standing.state == HandoverState::Claimed))
}

pub(crate) fn given_up_by(state: &State, id: &SpaceId, member: &MemberId) -> Result<bool> {
    let recorded = handovers::of_space(state, member, id)?;
    Ok(recorded.is_some_and(|recorded| decide::given_up(&recorded.standing)))
}

pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<FollowUps> {
    let mut follow_ups = FollowUps::default();
    for recorded in handovers::of_member(&tx.state(), member)? {
        let space = recorded.standing.handover.space;
        let (_, forgot) = handovers::change(tx, (member, &space), Event::Revoked)?;
        follow_ups = follow_ups.and(forgot);
    }
    Ok(follow_ups)
}
