use std::collections::HashSet;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{directory::Claimed, numbering::Revision};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::{numbers, records};
use crate::members::record::HubMemberKind;

shoal_store::stored_record! {
    pub(crate) SpaceClaimKind(StoredClaim) kind hub_space_claims {
        const REFERENCES: &'static [Reference<StoredClaim>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |claim| Some(Key::new(claim.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<StoredClaim>] = &[BY_MEMBER];

        fn key(claim: &StoredClaim) -> Key {
            Key::new(claim.space_id.as_str())
        }

        fn space(claim: &StoredClaim) -> Option<SpaceId> {
            Some(claim.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = SpaceClaimWriter;
    samples = vec![StoredClaim {
        space_id: SpaceId::from("space-0".to_owned()),
        member_id: MemberId::from("laptop".to_owned()),
        claimed_in: Revision::new(0),
    }];
}

shoal_store::stored_record! {
    pub(crate) RevisionKind(LastRevision) kind hub_revisions {
        fn key(_: &LastRevision) -> Key {
            Key::new(LATEST)
        }
    }
    schema = crate::SCHEMA;
    writer = RevisionWriter;
    samples = vec![LastRevision { revision: Revision::new(4) }];
}

const LATEST: &str = "latest";

const BY_MEMBER: Index<StoredClaim> = Index {
    name: "by_member",
    key: |claim| Some(Key::new(claim.member_id.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredClaim {
    space_id: SpaceId,
    member_id: MemberId,
    claimed_in: Revision,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct LastRevision {
    revision: Revision,
}

pub(super) struct Claim {
    pub(super) space: SpaceId,
    pub(super) claimed_in: Revision,
}

pub(super) struct Kept<'a> {
    pub(super) heard: Revision,
    pub(super) present: &'a HashSet<SpaceId>,
    pub(super) granted: &'a HashSet<SpaceId>,
}

pub(super) fn claim(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    records::ensure_admitted(&tx.state(), member)?;
    let claim = StoredClaim {
        space_id: id.clone(),
        member_id: member.clone(),
        claimed_in: next_revision(tx)?,
    };
    super::completion_owners::transfer(tx, id, member);
    tx.put(&SpaceClaimWriter::new(), claim);
    Ok(())
}

/// Another machine may have claimed the space since, or a
/// report of `member` spent the claim as it listed the space.
pub(super) fn refresh(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    let claimed_in = next_revision(tx)?;
    let state = tx.state();
    let Some(claim) = claim_of(&state, id, member) else {
        return Ok(());
    };
    let claim = StoredClaim {
        claimed_in,
        ..claim.clone()
    };
    tx.put(&SpaceClaimWriter::new(), claim);
    Ok(())
}

fn claim_of<'s>(state: &'s State, id: &SpaceId, member: &MemberId) -> Option<&'s StoredClaim> {
    let claim = state.get::<SpaceClaimKind>(&Key::new(id.as_str()))?;
    (&claim.member_id == member).then_some(claim)
}

pub(super) fn claimed_by(state: &State, id: &SpaceId, member: &MemberId) -> bool {
    claim_of(state, id, member).is_some()
}

pub(crate) fn claimant(state: &State, id: &SpaceId) -> Option<MemberId> {
    let claim = state.get::<SpaceClaimKind>(&Key::new(id.as_str()))?;
    Some(claim.member_id.clone())
}

/// The claims of the spaces no machine reported yet, each with the number
/// the hub keeps for its space.
pub(super) fn unlisted(state: &State) -> Vec<Claimed> {
    (state.all::<SpaceClaimKind>())
        .filter(|claim| !records::is_listed(state, &claim.space_id))
        .map(|claim| Claimed {
            machine: claim.member_id.clone(),
            space: claim.space_id.clone(),
            number: numbers::kept_for_space(state, &claim.space_id),
        })
        .collect()
}

pub(super) fn take_claim(tx: &Write<'_>, id: &SpaceId, member: &MemberId) -> Result<bool> {
    if !claimed_by(&tx.state(), id, member) {
        return Ok(false);
    }
    Ok(tx.remove(&SpaceClaimWriter::new(), &Key::new(id.as_str())))
}

pub(super) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    for claim in claims_of(&tx.state(), member) {
        tx.remove(&SpaceClaimWriter::new(), &Key::new(claim.space.as_str()));
    }
    Ok(())
}

pub(super) fn release_abandoned(tx: &Write<'_>, member: &MemberId, kept: &Kept<'_>) -> Result<()> {
    for space in abandoned(claims_of(&tx.state(), member), kept) {
        take_claim(tx, &space, member)?;
        numbers::release(tx, member, &space)?;
    }
    Ok(())
}

/// A claim taken after the answer may be of a space
/// the machine recorded after it wrote the report, so it waits for a later
/// report.
pub(super) fn abandoned(claims: Vec<Claim>, kept: &Kept<'_>) -> Vec<SpaceId> {
    (claims.into_iter())
        .filter(|claim| claim.claimed_in < kept.heard)
        .filter(|claim| !kept.present.contains(&claim.space))
        .filter(|claim| !kept.granted.contains(&claim.space))
        .map(|claim| claim.space)
        .collect()
}

pub(super) fn latest_revision(state: &State) -> Revision {
    state
        .get::<RevisionKind>(&Key::new(LATEST))
        .map(|last| last.revision)
        .unwrap_or_default()
}

pub(super) fn next_revision(tx: &Write<'_>) -> Result<Revision> {
    let revision = latest_revision(&tx.state()).next();
    tx.put(&RevisionWriter::new(), LastRevision { revision });
    Ok(revision)
}

fn claims_of(state: &State, member: &MemberId) -> Vec<Claim> {
    (state.find::<SpaceClaimKind>(&BY_MEMBER, &Key::new(member.as_str())))
        .map(|claim| Claim {
            space: claim.space_id.clone(),
            claimed_in: claim.claimed_in,
        })
        .collect()
}

#[cfg(test)]
mod tests;
