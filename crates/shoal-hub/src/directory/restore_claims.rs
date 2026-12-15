//! A restore's claim is granted in the transaction that reads the listing
//! and the other claims.
use anyhow::{Result, bail};
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_store::{State, Write};

use super::{numbers, records, space_claims};
use crate::members;
use crate::packages::handovers::claims;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) listed: Option<(MemberId, bool)>,
    pub(super) claimant: Option<MemberId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Refused {
    Runs(MemberId),
    Claims(MemberId),
}

pub(super) fn claim(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
) -> Result<Option<SpaceNumber>> {
    match refusal(member, &held(&tx.state(), id)) {
        Some(Refused::Runs(owner)) => bail!("machine {} runs the space", name(&tx.state(), &owner)),
        Some(Refused::Claims(claimant)) => {
            bail!("machine {} claims the space", name(&tx.state(), &claimant))
        }
        None => {}
    }
    claims::ensure_not_handed_elsewhere(&tx.state(), id, member)?;
    space_claims::claim(tx, member, id)?;
    numbers::keep_for_claim(tx, member, id)
}

pub(super) fn can_claim(state: &State, member: &MemberId, id: &SpaceId) -> bool {
    refusal(member, &held(state, id)).is_none()
}

fn held(state: &State, id: &SpaceId) -> Held {
    let listed =
        records::owner(state, id).map(|owner| (owner, records::listed_moved_away(state, id)));
    Held {
        listed,
        claimant: space_claims::claimant(state, id),
    }
}

pub(super) fn refusal(member: &MemberId, held: &Held) -> Option<Refused> {
    if let Some((owner, false)) = &held.listed
        && owner != member
    {
        return Some(Refused::Runs(owner.clone()));
    }
    (held.claimant.as_ref())
        .filter(|claimant| *claimant != member)
        .map(|claimant| Refused::Claims(claimant.clone()))
}

fn name(state: &State, id: &MemberId) -> String {
    members::name(state, id).unwrap_or_else(|| id.to_string())
}

#[cfg(test)]
mod tests;
