//! The hub's store of the CI jobs in its pool: a row per job beside its
//! pool row, keyed by its repository's origin and the forge's handle, and
//! the jobs the pool removed lately.
use std::collections::{BTreeMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::pool::JobKey;
use shoal_store::{Write, records::Json};

use super::decide;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// When a report last listed a pooled job, when its claimer recorded
    /// its space, which keeps the row while the forge lists it, and the
    /// spaces each reporting machine links its run to.
    PooledJobRecord(PooledJob) in hub_pool_jobs.record;
    schema = crate::SCHEMA;
    samples = vec![
        PooledJob {
            last_seen: UnixTime::from_seconds(1_700_000_000),
            recorded_at: None,
            links: BTreeMap::new(),
        },
        PooledJob {
            last_seen: UnixTime::from_seconds(1_700_000_000),
            recorded_at: None,
            links: BTreeMap::from([(
                "laptop".to_owned().into(),
                RunLinks {
                    polled_at: UnixTime::from_seconds(1_700_000_000),
                    spaces: Vec::new(),
                },
            )]),
        },
        PooledJob {
            last_seen: UnixTime::from_seconds(1_700_000_000),
            recorded_at: Some(UnixTime::from_seconds(1_700_000_010)),
            links: BTreeMap::from([(
                "desk".to_owned().into(),
                RunLinks {
                    polled_at: UnixTime::from_seconds(1_700_000_005),
                    spaces: vec!["work".into()],
                },
            )]),
        },
    ];
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct PooledJob {
    pub(crate) last_seen: UnixTime,
    /// When the hub recorded that its claimer holds it, by the hub's clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) recorded_at: Option<UnixTime>,
    /// The spaces each machine's latest report links the job's run to,
    /// whose union reaches the job.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) links: BTreeMap<MemberId, RunLinks>,
}

/// The spaces a machine's latest report links a job's run to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct RunLinks {
    /// When that report's poll began, by the machine's clock, so an older
    /// report of the machine, delivered later, changes nothing.
    pub(crate) polled_at: UnixTime,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) spaces: Vec<SpaceId>,
}

shoal_store::stored_record! {
    /// When the pool removed a job.
    GoneJobRecord(GoneJob) in hub_pool_gone_jobs.record;
    schema = crate::SCHEMA;
    samples = vec![GoneJob { removed_at: UnixTime::from_seconds(1_700_000_000) }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct GoneJob {
    removed_at: UnixTime,
}

/// A pooled job's row: its space, its key and its record.
#[derive(Debug, Clone)]
pub(crate) struct JobRow {
    pub(crate) space: SpaceId,
    pub(crate) key: JobKey,
    pub(crate) job: PooledJob,
}

/// Record that the pooled space `space` holds the job of `key`, as `job`
/// says.
pub(crate) fn add(tx: &Write<'_>, space: &SpaceId, key: &JobKey, job: PooledJob) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_pool_jobs(space_id, origin, handle, record) VALUES (?1,?2,?3,?4)",
        params![
            space,
            key.origin,
            key.handle,
            Json::<PooledJobRecord>::new(job)
        ],
    )?;
    Ok(())
}

/// Replace the record of the pooled job of `space`, if the pool has it.
pub(crate) fn set(tx: &Write<'_>, space: &SpaceId, job: PooledJob) -> Result<()> {
    tx.execute(
        "UPDATE hub_pool_jobs SET record=?2 WHERE space_id=?1",
        params![space, Json::<PooledJobRecord>::new(job)],
    )?;
    Ok(())
}

/// The pooled jobs of the repository of `origin`.
pub(crate) fn of_origin(db: &Connection, origin: &str) -> Result<Vec<JobRow>> {
    read(db, "WHERE origin=?1", [origin])
}

/// Every pooled job.
pub(crate) fn all(db: &Connection) -> Result<Vec<JobRow>> {
    read(db, "", [])
}

/// The pooled job of `space`, none for a pooled start or a space the pool
/// has not.
pub(crate) fn of_space(db: &Connection, space: &SpaceId) -> Result<Option<JobRow>> {
    Ok(read(db, "WHERE space_id=?1", [space])?.pop())
}

fn read<P: rusqlite::Params>(db: &Connection, filter: &str, params: P) -> Result<Vec<JobRow>> {
    let mut statement = db.prepare(&format!(
        "SELECT space_id, origin, handle, record FROM hub_pool_jobs {filter}"
    ))?;
    let rows = statement.query_map(params, |row| {
        Ok(JobRow {
            space: row.get(0)?,
            key: JobKey {
                origin: row.get(1)?,
                handle: row.get(2)?,
            },
            job: row.get::<_, Json<PooledJobRecord>>(3)?.into_inner(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Take the job of `space` out of the pool with its pool row, and remember
/// it as removed at `now`. Returns its key, none where the pool had no job
/// there.
pub(crate) fn remove(tx: &Write<'_>, space: &SpaceId, now: UnixTime) -> Result<Option<JobKey>> {
    let Some(row) = of_space(tx, space)? else {
        return Ok(None);
    };
    tx.execute("DELETE FROM hub_pool WHERE space_id=?1", [space])?;
    tx.execute(
        "INSERT INTO hub_pool_gone_jobs(origin, handle, record) VALUES (?1,?2,?3)
         ON CONFLICT(origin, handle) DO UPDATE SET record=excluded.record",
        params![
            row.key.origin,
            row.key.handle,
            Json::<GoneJobRecord>::new(GoneJob { removed_at: now })
        ],
    )?;
    Ok(Some(row.key))
}

/// Take the job of `space` out of the pool with its pool row, as a
/// machine's own copy of the job replaces it, so the pool keeps it still.
pub(crate) fn replace(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    tx.execute("DELETE FROM hub_pool WHERE space_id=?1", [space])?;
    Ok(())
}

/// The handles of the jobs of the repository of `origin` that the pool
/// removed lately, as of `now`, forgetting those it no longer remembers.
pub(crate) fn gone(tx: &Write<'_>, origin: &str, now: UnixTime) -> Result<HashSet<String>> {
    let rows: Vec<(String, Json<GoneJobRecord>)> = tx
        .prepare("SELECT handle, record FROM hub_pool_gone_jobs WHERE origin=?1")?
        .query_map([origin], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut gone = HashSet::new();
    for (handle, record) in rows {
        if decide::remembered(record.into_inner().removed_at, now) {
            gone.insert(handle);
        } else {
            tx.execute(
                "DELETE FROM hub_pool_gone_jobs WHERE origin=?1 AND handle=?2",
                params![origin, handle],
            )?;
        }
    }
    Ok(gone)
}
