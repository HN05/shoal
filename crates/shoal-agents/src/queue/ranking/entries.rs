//! The waiting entries as ranking sees them: the queue's waiting rows and
//! the one-shot runs waiting for admission, in the order they arrived.
use std::collections::HashMap;

use anyhow::{Context, Result};
use rusqlite::Connection;

use crate::{
    forge::ci::runner::{JobRun, Trigger},
    model::QueuedJob,
    queue::state::{MeasuredKind, OneShotWork, WaitingOneShot},
    state::{QueueKind, QueueState},
};
use shoal_ids::{
    execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::time::UnixTime;
use shoal_schedule::{
    priority::Priority,
    rank::Tier,
    snapshot::{Entry, PINNED, Work},
};

/// Whether a waiting job's run is on a PR head that Shoal recorded
/// conflicting with its base.
pub type Conflicting<'a> = &'a dyn Fn(&JobRun) -> Result<bool>;

/// The waiting entries, the queue's and `oneshots`, numbered in the order
/// they arrived; `jobs` holds the spaces each waiting job serves now.
pub fn waiting(
    db: &Connection,
    jobs: &HashMap<QueueEntryId, Vec<SpaceId>>,
    conflicting: Conflicting<'_>,
    oneshots: &[WaitingOneShot],
) -> Result<Vec<Entry>> {
    let mut arrived = queued(db, jobs, conflicting)?;
    arrived.extend(oneshots.iter().map(oneshot));
    // A one-shot run arrived after the entry it was queued after; the stable
    // sort keeps the order within each kind.
    arrived.sort_by_key(|(after, _)| *after);
    let entries = arrived.into_iter().map(|(_, entry)| entry);
    Ok(entries
        .enumerate()
        .map(|(arrival, entry)| Entry { arrival, ..entry })
        .collect())
}

/// When an entry arrived: after the queue entry of this sequence number, as
/// a one-shot run, or as that entry itself.
type Arrived = (i64, bool);

/// The queue's waiting entries in arrival order, each with when it arrived.
fn queued(
    db: &Connection,
    jobs: &HashMap<QueueEntryId, Vec<SpaceId>>,
    conflicting: Conflicting<'_>,
) -> Result<Vec<(Arrived, Entry)>> {
    let rows = db
        .prepare(
            "SELECT q.seq,q.id,q.kind,e.record,q.space_id,q.job,q.execution_id,q.repository_id,
                q.handle
             FROM agent_queue q JOIN queue_entries e ON e.entry_id=q.id
             WHERE q.state=?1 ORDER BY q.seq",
        )?
        .query_map([QueueState::Queued], |row| {
            let queued = crate::queue::store::record::queued(row)?;
            let priority: Option<Priority> = queued.priority();
            let record = queued.into_entry();
            Ok((
                row.get::<_, i64>("seq")?,
                row.get::<_, QueueEntryId>("id")?,
                row.get::<_, QueueKind>("kind")?,
                record.name.to_string(),
                record.created_at,
                row.get::<_, Option<SpaceId>>("space_id")?,
                shoal_store::jobs::queued_job(row)?,
                priority,
                row.get::<_, Option<ExecutionId>>("execution_id")?,
                row.get::<_, Option<RepositoryId>>("repository_id")?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut entries = Vec::new();
    let caches = prompt_caches(db)?;
    for (seq, id, kind, name, queued_at, space, job, priority, execution, repository) in rows {
        let prompt_cache_until = execution.and_then(|execution| caches.get(&execution).copied());
        let work = work(kind, space, job, jobs.get(&id), conflicting)?;
        let entry = Entry {
            id,
            name,
            priority,
            work,
            queued_at,
            arrival: 0,
            prompt_cache_until,
            repository,
            areas: Vec::new(),
            scarcity: PINNED,
        };
        entries.push(((seq, false), entry));
    }
    Ok(entries)
}

/// When the prompt cache of each execution's idle agent expires.
fn prompt_caches(db: &Connection) -> Result<HashMap<ExecutionId, UnixTime>> {
    Ok((crate::turn_state::store::all(db)?.into_iter())
        .filter_map(|(_, recorded)| Some((recorded.execution?, recorded.prompt_cache_expires_at?)))
        .collect())
}

/// The waiting one-shot run `oneshot`, with when it arrived: one that
/// serves nothing arrived after every queue entry.
fn oneshot(oneshot: &WaitingOneShot) -> (Arrived, Entry) {
    let serving = oneshot.serving.as_ref();
    let after = serving.map_or(i64::MAX, |serving| serving.queued_after);
    let entry = Entry {
        id: oneshot.id.clone(),
        name: oneshot_name(&oneshot.work),
        priority: None,
        work: oneshot_work(oneshot),
        queued_at: oneshot.requested_at,
        arrival: 0,
        prompt_cache_until: None,
        repository: None,
        areas: Vec::new(),
        scarcity: PINNED,
    };
    ((after, true), entry)
}

/// What the waiting one-shot run `oneshot` starts.
fn oneshot_work(oneshot: &WaitingOneShot) -> Work {
    match &oneshot.work {
        OneShotWork::Measured(measured) if matches!(measured.kind, MeasuredKind::SeedBuild(_)) => {
            Work::SeedBuild
        }
        _ => Work::OneShot {
            space: (oneshot.serving.as_ref()).map(|serving| serving.space.clone()),
        },
    }
}

/// What `shoal queue` calls a one-shot run of `work`.
pub fn oneshot_name(work: &OneShotWork) -> String {
    match work {
        OneShotWork::Review => "review".into(),
        OneShotWork::Measured(measured) => match &measured.kind {
            MeasuredKind::Command(command) => format!("shoal run {command}"),
            MeasuredKind::SeedBuild(_) => "seed build".into(),
        },
    }
}

/// What an entry of `kind` in `space` starts; `job` is a job's entry's job,
/// and `linked` the spaces it serves now, when known.
fn work(
    kind: QueueKind,
    space: Option<SpaceId>,
    job: Option<QueuedJob>,
    linked: Option<&Vec<SpaceId>>,
    conflicting: Conflicting<'_>,
) -> Result<Work> {
    Ok(match (kind, space) {
        (QueueKind::Job, _) => {
            let job = job.context("a job's entry names no job")?;
            Work::Job {
                tier: job_tier(&job, conflicting)?,
                spaces: linked.cloned().unwrap_or(job.space_ids),
            }
        }
        (QueueKind::Restore, Some(space)) => Work::Restore { space },
        (_, space) => Work::Launch { space },
    })
}

/// A job's own tier: conflicting on a PR head that must be rebased before
/// it merges, checking on another PR head or the default branch, which every
/// agent with an open PR waits for, else new.
fn job_tier(job: &QueuedJob, conflicting: Conflicting<'_>) -> Result<Tier> {
    Ok(match job.run.trigger {
        Trigger::Pull { .. } if conflicting(&job.run)? => Tier::Conflicting,
        Trigger::Pull { .. } => Tier::Checking,
        _ if job.default_branch => Tier::Checking,
        _ => Tier::New,
    })
}

#[cfg(test)]
mod tests;
