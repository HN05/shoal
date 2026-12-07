//! The machines' claims of space IDs, which let a machine's report take an ID
//! over, and their release once the machine no longer has the space.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::numbering::Revision;
use shoal_store::{Write, records::Json};

use super::{numbers, records::ensure_admitted};

shoal_store::stored_record! {
    /// The revision in which the hub took a claim.
    pub(super) ClaimRecord(StoredClaim) in hub_space_claims.record;
    schema = crate::SCHEMA;
    samples = vec![StoredClaim {
        claimed_in: Revision::new(0),
    }];
}

/// What the hub keeps of a claim in its record.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredClaim {
    pub(super) claimed_in: Revision,
}

/// A claim of `member`, with the revision the hub took it in.
pub(super) struct Claim {
    pub(super) space: SpaceId,
    pub(super) claimed_in: Revision,
}

/// What `member` has of the spaces it claimed, as a report tells it.
pub(super) struct Kept<'a> {
    /// The revision of the answer the machine heard before it wrote the
    /// report.
    pub(super) heard: Revision,
    /// The spaces it had, or kept the removal records of, which a restore
    /// lists again under their IDs, as it read them at once.
    pub(super) present: &'a HashSet<SpaceId>,
    /// The pooled spaces granted to it, which it confirms once it records
    /// them.
    pub(super) granted: &'a HashSet<SpaceId>,
}

/// Record that `member` claims the space `id` from this revision, unless
/// the hub revoked it meanwhile. A claim taken again counts from this one.
pub(super) fn claim(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    ensure_admitted(tx, member)?;
    let record = StoredClaim {
        claimed_in: next_revision(tx)?,
    };
    tx.execute(
        "INSERT INTO hub_space_claims(space_id, member_id, record) VALUES (?1,?2,?3)
         ON CONFLICT(space_id) DO UPDATE
            SET member_id=excluded.member_id, record=excluded.record",
        params![id, member, Json::<ClaimRecord>::new(record)],
    )?;
    Ok(())
}

/// Count `member`'s claim of the space `id` from this revision, while it
/// still holds one: another machine may have claimed the space since, or a
/// report of `member` spent the claim as it listed the space.
pub(super) fn refresh(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    let record = StoredClaim {
        claimed_in: next_revision(tx)?,
    };
    tx.execute(
        "UPDATE hub_space_claims SET record=?3 WHERE space_id=?1 AND member_id=?2",
        params![id, member, Json::<ClaimRecord>::new(record)],
    )?;
    Ok(())
}

/// Whether `member` claims the space `id`.
pub(super) fn claimed_by(tx: &Connection, id: &SpaceId, member: &MemberId) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_space_claims WHERE space_id=?1 AND member_id=?2)",
        params![id, member],
        |row| row.get(0),
    )?)
}

/// The machine that claims the space `id`, if any.
pub(super) fn claimant(tx: &Connection, id: &SpaceId) -> Result<Option<MemberId>> {
    Ok(tx
        .query_row(
            "SELECT member_id FROM hub_space_claims WHERE space_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

/// Whether `member` claimed the space `id`, a claim this spends.
pub(super) fn take_claim(tx: &Write<'_>, id: &SpaceId, member: &MemberId) -> Result<bool> {
    let taken = tx.execute(
        "DELETE FROM hub_space_claims WHERE space_id=?1 AND member_id=?2",
        params![id, member],
    )?;
    Ok(taken > 0)
}

/// Drop every claim of `member`, as once the hub revoked it.
pub(super) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute("DELETE FROM hub_space_claims WHERE member_id=?1", [member])?;
    Ok(())
}

/// Release each claim of `member` that its report, applied in this
/// transaction, shows it no longer needs, with the number the hub keeps for
/// that space, as [`abandoned`] decides.
pub(super) fn release_abandoned(tx: &Write<'_>, member: &MemberId, kept: &Kept<'_>) -> Result<()> {
    for space in abandoned(claims_of(tx, member)?, kept) {
        take_claim(tx, &space, member)?;
        numbers::release(tx, member, &space)?;
    }
    Ok(())
}

/// The spaces of `claims` the machine no longer needs, once its report
/// listed every space it has: those the hub claimed for it before the
/// answer it `heard`, which it neither had nor kept the removal record of,
/// and has no grant of. A claim taken after the answer may be of a space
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

/// The next revision, later than every one taken before it committed.
/// `AUTOINCREMENT` never hands a revision out twice, though only the latest
/// row stays.
pub(super) fn next_revision(tx: &Write<'_>) -> Result<Revision> {
    tx.execute("INSERT INTO hub_revisions DEFAULT VALUES", [])?;
    let revision = tx.last_insert_rowid();
    tx.execute("DELETE FROM hub_revisions WHERE revision < ?1", [revision])?;
    Ok(Revision::new(u64::try_from(revision)?))
}

/// The claims of `member`.
fn claims_of(tx: &Connection, member: &MemberId) -> Result<Vec<Claim>> {
    let mut statement =
        tx.prepare("SELECT space_id, record FROM hub_space_claims WHERE member_id=?1")?;
    let claims = statement.query_map([member], |row| {
        let record = row.get::<_, Json<ClaimRecord>>(1)?.into_inner();
        Ok(Claim {
            space: row.get(0)?,
            claimed_in: record.claimed_in,
        })
    })?;
    Ok(claims.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
