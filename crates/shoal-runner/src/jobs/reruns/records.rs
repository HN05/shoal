//! The rows of the jobs Shoal stopped, which wait to rerun.
use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::{items::reference::ItemRef, numbers::JobId};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::time::UnixTime;
use shoal_store::Write;
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// What a stopped job's row holds beside its run, its ID and its
    /// repository.
    StoppedJobRecord(StoredJob) in ci_job_reruns.record;
    schema = crate::SCHEMA;
    samples = tests::jobs();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredJob {
    name: String,
    stopped_at: UnixTime,
    cut_off_by: Option<String>,
}

/// A job Shoal ended, waiting to rerun.
pub struct StoppedJob {
    pub run: ItemRef,
    pub id: JobId,
    pub name: String,
    pub repository_id: RepositoryId,
    pub stopped_at: UnixTime,
    /// What cut it off, which its rerun tells the user; none for a stop of
    /// load protection's.
    pub cut_off_by: Option<String>,
}

/// Keep `job` to rerun, in place of an earlier stop of the same job.
pub fn keep(tx: &Write<'_>, job: &StoppedJob) -> Result<()> {
    let record = Json::<StoppedJobRecord>::new(StoredJob {
        name: job.name.clone(),
        stopped_at: job.stopped_at,
        cut_off_by: job.cut_off_by.clone(),
    });
    tx.execute(
        "INSERT OR REPLACE INTO ci_job_reruns(run_url,job_id,repository_id,record)
         VALUES (?1,?2,?3,?4)",
        params![job.run, job.id, job.repository_id, record],
    )?;
    Ok(())
}

pub fn stopped(db: &Connection) -> Result<Vec<StoppedJob>> {
    let mut statement =
        db.prepare("SELECT run_url,job_id,repository_id,record FROM ci_job_reruns")?;
    let rows = statement.query_map([], |row| {
        let StoredJob {
            name,
            stopped_at,
            cut_off_by,
        } = row.get::<_, Json<StoppedJobRecord>>(3)?.into_inner();
        Ok(StoppedJob {
            run: row.get(0)?,
            id: row.get(1)?,
            name,
            repository_id: row.get(2)?,
            stopped_at,
            cut_off_by,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Forget the job `id` of `run`, which `repository` stopped.
pub fn forget(tx: &Write<'_>, run: &ItemRef, id: JobId, repository: &RepositoryId) -> Result<()> {
    tx.execute(
        "DELETE FROM ci_job_reruns WHERE run_url=?1 AND job_id=?2 AND repository_id=?3",
        params![run, id, repository],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
