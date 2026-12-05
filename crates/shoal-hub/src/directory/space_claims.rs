//! The machines' claims of space IDs, which let a machine's report take an ID
//! over.
use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::{Write, records::Json};

use super::records::ensure_admitted;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// When the hub took a claim.
    pub(super) ClaimRecord(StoredClaim) in hub_space_claims.record;
    schema = crate::SCHEMA;
    samples = vec![StoredClaim {
        claimed_at: UnixTime::from_seconds(0),
    }];
}

/// What the hub keeps of a claim in its record.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredClaim {
    pub(super) claimed_at: UnixTime,
}

/// Record that `member` claims the space `id` from `now`, unless the hub
/// revoked it meanwhile. A claim taken again counts from `now`.
pub(super) fn claim(tx: &Write<'_>, member: &MemberId, id: &SpaceId, now: UnixTime) -> Result<()> {
    ensure_admitted(tx, member)?;
    let record = StoredClaim { claimed_at: now };
    tx.execute(
        "INSERT INTO hub_space_claims(space_id, member_id, record) VALUES (?1,?2,?3)
         ON CONFLICT(space_id) DO UPDATE
            SET member_id=excluded.member_id, record=excluded.record",
        params![id, member, Json::<ClaimRecord>::new(record)],
    )?;
    Ok(())
}

/// Count `member`'s claim of the space `id` from `now`, while it still
/// holds one: another machine may have claimed the space since, or a
/// report of `member` spent the claim as it listed the space.
pub(super) fn refresh(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    now: UnixTime,
) -> Result<()> {
    let record = StoredClaim { claimed_at: now };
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
