//! The hub's rows of the cut-off jobs it keeps to rerun.
use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::reruns::CutOffJob;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a kept job's row holds beside its run, its ID and its machine.
    HeldJobRecord(StoredJob) in hub_ci_job_reruns.record;
    schema = crate::SCHEMA;
    samples = tests::jobs();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredJob {
    name: String,
    cut_off_by: String,
    stopped_at: UnixTime,
}

/// A job the hub keeps to rerun, which the machine `member` cut off.
#[derive(Debug)]
pub(super) struct Held {
    pub job: CutOffJob,
    pub member: MemberId,
}

/// Keep `jobs`, which `member` cut off, beside those the hub keeps.
pub(super) fn keep(tx: &Write<'_>, member: &MemberId, jobs: &[CutOffJob]) -> Result<()> {
    let mut insert = tx.prepare(
        "INSERT OR REPLACE INTO hub_ci_job_reruns(run_url,job_id,member_id,record)
         VALUES (?1,?2,?3,?4)",
    )?;
    for job in jobs {
        let record = Json::<HeldJobRecord>::new(StoredJob {
            name: job.name.clone(),
            cut_off_by: job.cut_off_by.clone(),
            stopped_at: job.stopped_at,
        });
        insert.execute(params![job.run, job.job, member, record])?;
    }
    Ok(())
}

pub(super) fn held_jobs(tx: &Connection) -> Result<Vec<Held>> {
    let mut statement =
        tx.prepare("SELECT run_url,job_id,record,member_id FROM hub_ci_job_reruns")?;
    let rows = statement.query_map([], |row| {
        let StoredJob {
            name,
            cut_off_by,
            stopped_at,
        } = row.get::<_, Json<HeldJobRecord>>(2)?.into_inner();
        Ok(Held {
            job: CutOffJob {
                run: row.get(0)?,
                job: row.get(1)?,
                name,
                cut_off_by,
                stopped_at,
            },
            member: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Forget `job`, which needs no more tries.
pub(super) fn forget(tx: &Write<'_>, job: &CutOffJob) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_ci_job_reruns WHERE run_url=?1 AND job_id=?2",
        params![job.run, job.job],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
