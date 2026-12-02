//! Grace periods of unattended removals, stored so that restarts keep them.
use crate::Spaces;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;
use std::time::Duration;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a grace period keeps beside its space and whether this pass
    /// claimed it.
    GraceRecord(Grace) in cleanup_grace.record;
    schema = crate::SCHEMA;
    samples = tests::graces();
}

/// What a grace period's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct Grace {
    /// When the grace period ends.
    cleanup_at: UnixTime,
}

impl Spaces {
    /// Starts the grace period now when none runs, and records that this
    /// pass still wants to remove the space.
    pub async fn claim_grace(&self, id: &SpaceId, grace: Duration) -> Result<UnixTime> {
        let id = id.to_owned();
        let cleanup_at = UnixTime::now() + grace;
        self.store.write(move |db| claim(db, &id, cleanup_at)).await
    }

    /// None while no grace period runs.
    pub async fn cleanup_at(&self, id: &SpaceId) -> Result<Option<UnixTime>> {
        let id = id.to_owned();
        self.store.read(move |db| cleanup_at(db, &id)).await
    }

    /// Each removal attempt in the pass claims its grace period again.
    pub async fn begin_grace_pass(&self) -> Result<()> {
        self.store
            .write(|db| {
                db.execute("UPDATE cleanup_grace SET claimed=0", [])?;
                Ok(())
            })
            .await
    }

    /// Those spaces stopped qualifying, so a later attempt starts a new
    /// grace period.
    pub async fn end_unclaimed_grace(&self) -> Result<()> {
        self.store
            .write(|db| {
                db.execute("DELETE FROM cleanup_grace WHERE claimed=0", [])?;
                Ok(())
            })
            .await
    }

    /// End the grace period of the space `id` that runs.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn end_grace(&self, id: &SpaceId) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |db| {
                let ended = Json::<GraceRecord>::new(Grace {
                    cleanup_at: UnixTime::from_seconds(0),
                });
                db.execute(
                    "UPDATE cleanup_grace SET record=?2 WHERE space_id=?1",
                    params![id, ended],
                )?;
                Ok(())
            })
            .await
    }
}

/// Claim the grace period of the space `id` for this pass, starting one
/// that ends at `cleanup_at` when none runs, and return when it ends.
fn claim(db: &Write<'_>, id: &SpaceId, cleanup_at: UnixTime) -> Result<UnixTime> {
    let started = Json::<GraceRecord>::new(Grace { cleanup_at });
    let record: Json<GraceRecord> = db.query_row(
        "INSERT INTO cleanup_grace(space_id, claimed, record) VALUES (?1, 1, ?2)
         ON CONFLICT(space_id) DO UPDATE SET claimed=1
         RETURNING record",
        params![id, started],
        |row| row.get(0),
    )?;
    Ok(record.into_inner().cleanup_at)
}

fn cleanup_at(db: &Connection, id: &SpaceId) -> Result<Option<UnixTime>> {
    let record: Option<Json<GraceRecord>> = db
        .query_row(
            "SELECT record FROM cleanup_grace WHERE space_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(record.map(|record| record.into_inner().cleanup_at))
}

#[cfg(test)]
mod tests;
