//! A restore's claim of a space ID the directory lists on a machine that
//! reported the space moved away, granted in the transaction that reads the
//! listing and the other claims.
use anyhow::{Result, bail};
use rusqlite::Connection;
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_store::{Read, Write};

use super::{numbers, records, space_claims};
use crate::members;
use crate::packages::handovers::claims;

/// What the directory holds of a space another machine may have: the machine
/// it lists the space under, with whether that machine reported it moved
/// away, and the machine that claims it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) listed: Option<(MemberId, bool)>,
    pub(super) claimant: Option<MemberId>,
}

/// Why a restore may not claim a space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Refused {
    /// The machine runs the space.
    Runs(MemberId),
    /// The machine claims the space, as an import or another restore does.
    Claims(MemberId),
}

/// Record that `member` claims the space `id`, whose removal record it
/// restores, and return the number the space keeps. Refused as
/// [`refusal`] says, and while the hub hands the space over to another
/// machine.
pub(super) fn claim(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
) -> Result<Option<SpaceNumber>> {
    match refusal(member, &held(&tx.read(), id)?) {
        Some(Refused::Runs(owner)) => bail!("machine {} runs the space", name(tx, &owner)?),
        Some(Refused::Claims(claimant)) => {
            bail!("machine {} claims the space", name(tx, &claimant)?)
        }
        None => {}
    }
    claims::ensure_not_handed_elsewhere(&tx.read(), id, member)?;
    space_claims::claim(tx, member, id)?;
    numbers::keep_for_claim(tx, member, id)
}

/// What the directory holds of the space `id`.
fn held(read: &Read<'_>, id: &SpaceId) -> Result<Held> {
    let listed = match records::owner(read, id)? {
        Some(owner) => Some((owner, records::listed_moved_away(read, id)?)),
        None => None,
    };
    Ok(Held {
        listed,
        claimant: space_claims::claimant(read.state(), id),
    })
}

/// Why `member` may not claim a space the directory holds as `held`.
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

/// The name of the machine `id`, else its ID.
fn name(tx: &Connection, id: &MemberId) -> Result<String> {
    Ok(members::name(tx, id)?.unwrap_or_else(|| id.to_string()))
}

#[cfg(test)]
mod tests;
