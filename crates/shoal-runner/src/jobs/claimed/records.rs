//! The rows of the jobs the runner claimed: core's `ci_jobs` holds each
//! claim's repository and workspace for the other subsystems, and the
//! runner's `ci_job_claims` the rest, keyed on that row.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::run_usage::RunStop;
use shoal_forge_types::numbers::RunnerId;
use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId};
use shoal_store::Write;
use shoal_store::jobs::StoredJob;
use shoal_store::records::Json;

use super::ClaimedJob;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A claimed job beside its ID: the job, what runs it and what it used.
    ClaimRecord(StoredClaim) in ci_job_claims.record;
    schema = crate::SCHEMA;
    samples = tests::claims();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredClaim {
    job: StoredJob,
    handle: String,
    started_at: UnixTime,
    launched_at: Option<UnixTime>,
    execution_id: Option<ExecutionId>,
    runner_id: Option<RunnerId>,
    peak_memory: Option<u64>,
    usage_recorded: bool,
    stop: Option<RunStop>,
    oom_killed: bool,
    taken: bool,
}

/// A job the runner claimed, with what its row keeps of its run.
pub struct Claim {
    pub job: ClaimedJob,
    /// When the runner claimed it.
    pub started_at: UnixTime,
    /// The most memory a sample saw its workspace use.
    pub peak_memory: Option<u64>,
    /// Whether a run of it is kept for its job's cost, or discarded.
    pub usage_recorded: bool,
    /// What Shoal stopped its run for, once it did.
    pub stop: Option<RunStop>,
    /// Whether the kernel's OOM killer killed a process of it.
    pub oom_killed: bool,
}

impl Claim {
    /// A claim of `job` at `now`, which nothing ran yet.
    pub fn new(job: ClaimedJob, now: UnixTime) -> Self {
        Self {
            job,
            started_at: now,
            peak_memory: None,
            usage_recorded: false,
            stop: None,
            oom_killed: false,
        }
    }

    fn record(&self) -> Json<ClaimRecord> {
        let job = &self.job;
        Json::new(StoredClaim {
            job: StoredJob::of(&job.job),
            handle: job.job.job.handle.clone(),
            started_at: self.started_at,
            launched_at: job.launched_at,
            execution_id: job.execution_id.clone(),
            runner_id: job.runner_id,
            peak_memory: self.peak_memory,
            usage_recorded: self.usage_recorded,
            stop: self.stop,
            oom_killed: self.oom_killed,
            taken: job.taken,
        })
    }
}

const COLUMNS: &str = "c.id,c.repository_id,c.workspace_id,d.record";

fn claim(row: &rusqlite::Row<'_>) -> rusqlite::Result<Claim> {
    let stored = row.get::<_, Json<ClaimRecord>>(3)?.into_inner();
    Ok(Claim {
        job: ClaimedJob {
            id: row.get(0)?,
            repository_id: row.get(1)?,
            workspace_id: row.get(2)?,
            execution_id: stored.execution_id,
            launched_at: stored.launched_at,
            job: stored.job.into_job(stored.handle),
            runner_id: stored.runner_id,
            taken: stored.taken,
        },
        started_at: stored.started_at,
        peak_memory: stored.peak_memory,
        usage_recorded: stored.usage_recorded,
        stop: stored.stop,
        oom_killed: stored.oom_killed,
    })
}

/// The jobs the runner claimed, in the order it claimed them.
pub fn claims(db: &Connection) -> Result<Vec<Claim>> {
    let mut claims = db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM ci_jobs c JOIN ci_job_claims d USING(id) ORDER BY c.rowid"
        ))?
        .query_map([], claim)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    in_claim_order(&mut claims);
    Ok(claims)
}

/// Order `claims`, which come in the order their rows were made, by when
/// the runner claimed them.
fn in_claim_order(claims: &mut [Claim]) {
    claims.sort_by_key(|claim| claim.started_at);
}

pub fn get(db: &Connection, id: &QueueEntryId) -> Result<Option<Claim>> {
    Ok(db
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM ci_jobs c JOIN ci_job_claims d USING(id) WHERE c.id=?1"
            ),
            [id],
            claim,
        )
        .optional()?)
}

/// Record `claim` as a job the runner claimed.
pub fn add(db: &Write<'_>, claim: &Claim) -> Result<()> {
    let job = &claim.job;
    db.execute(
        "INSERT INTO ci_jobs(id,repository_id,workspace_id) VALUES (?1,?2,?3)",
        params![job.id, job.repository_id, job.workspace_id],
    )?;
    db.execute(
        "INSERT INTO ci_job_claims(id,record) VALUES (?1,?2)",
        params![job.id, claim.record()],
    )?;
    Ok(())
}

/// Change the claimed job `id` with `change`, when the runner still
/// claims it.
pub fn amend(db: &Write<'_>, id: &QueueEntryId, change: impl FnOnce(&mut Claim)) -> Result<()> {
    let Some(mut claim) = get(db, id)? else {
        return Ok(());
    };
    change(&mut claim);
    db.execute(
        "UPDATE ci_job_claims SET record=?2 WHERE id=?1",
        params![id, claim.record()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
