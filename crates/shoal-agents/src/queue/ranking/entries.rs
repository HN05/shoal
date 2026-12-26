//! The waiting entries as ranking sees them: the queue's waiting rows and
//! the one-shot runs waiting for admission, in the order they arrived.
use shoal_store::State;
use std::collections::HashMap;

use anyhow::{Context, Result};

use crate::{
    forge::ci::runner::{JobRun, Trigger},
    model::QueuedJob,
    queue::state::{Measured, MeasuredKind, OneShotWork, WaitingOneShot},
    state::{QueueKind, QueueState},
};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::rank::Tier;
use shoal_schedule::{
    run_order::RunPlace,
    snapshot::{Entry, PINNED, Work},
};

/// Whether a waiting job's run is on a PR head that Shoal recorded
/// conflicting with its base.
pub type Conflicting<'a> = &'a dyn Fn(&JobRun) -> Result<bool>;

/// The caches of a repository whose seed build, which waits or runs,
/// waiting work of the repository waits for, should it start from their
/// seeds.
pub type AwaitedSeeds<'a> = &'a dyn Fn(&RepositoryId, SeedConsumer<'_>) -> Result<Vec<String>>;

/// Waiting work that may start from its repository's seed.
pub enum SeedConsumer<'a> {
    /// A CI job, which builds its run's commit, on the host or in its
    /// workspace's containers as its labels ask.
    Job(&'a QueuedJob),
    /// A launch in `space`, which may wait for its worktree.
    Launch(&'a SpaceId),
}

/// What ranking asks the rest of the daemon about the waiting entries.
pub struct Lookups<'a> {
    pub conflicting: Conflicting<'a>,
    pub awaited_seeds: AwaitedSeeds<'a>,
}

/// The waiting entries, the queue's and `oneshots`, numbered in the order
/// they arrived; `jobs` holds the spaces each waiting job serves now.
pub fn waiting(
    state: &State,
    jobs: &HashMap<QueueEntryId, Vec<SpaceId>>,
    lookups: &Lookups<'_>,
    oneshots: &[WaitingOneShot],
) -> Result<Vec<Entry>> {
    let mut arrived = queued(state, jobs, lookups)?;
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
    state: &State,
    jobs: &HashMap<QueueEntryId, Vec<SpaceId>>,
    lookups: &Lookups<'_>,
) -> Result<Vec<(Arrived, Entry)>> {
    let waiting = (crate::queue::store::record::entries(state).into_iter())
        .filter(|entry| entry.state() == QueueState::Queued);
    let rows = waiting.map(|entry| {
        let record = entry.queued.entry();
        (
            entry.core.number,
            entry.core.id.clone(),
            entry.kind(),
            record.name.to_string(),
            record.created_at,
            entry.core.space_id.clone(),
            entry.core.queued_job(),
            entry.queued.priority(),
            entry.core.repository_id.clone(),
        )
    });
    let mut entries = Vec::new();
    for (seq, id, kind, name, queued_at, space, job, priority, repository) in rows {
        let awaited_seeds = match (&repository, consumer(kind, space.as_ref(), job.as_ref())) {
            (Some(repository), Some(consumer)) => (lookups.awaited_seeds)(repository, consumer)?,
            _ => Vec::new(),
        };
        let work = work(kind, space, job, jobs.get(&id), lookups.conflicting)?;
        let entry = Entry {
            id,
            name,
            priority,
            work,
            queued_at,
            arrival: 0,
            repository,
            areas: Vec::new(),
            scarcity: PINNED,
            awaited_seeds,
        };
        entries.push(((seq, false), entry));
    }
    Ok(entries)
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
        repository: Some(oneshot.repository.clone()),
        areas: Vec::new(),
        scarcity: PINNED,
        awaited_seeds: Vec::new(),
    };
    ((after, true), entry)
}

/// What the waiting one-shot run `oneshot` starts.
fn oneshot_work(oneshot: &WaitingOneShot) -> Work {
    match &oneshot.work {
        OneShotWork::Measured(Measured {
            kind: MeasuredKind::SeedBuild { cache, .. },
            ..
        }) => Work::SeedBuild {
            cache: cache.clone(),
        },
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
            MeasuredKind::SeedBuild { cache, .. } => format!("warming {cache}"),
        },
    }
}

/// The work of an entry of `kind` in `space` that may start from the seed,
/// with `job` a job's entry's job.
fn consumer<'a>(
    kind: QueueKind,
    space: Option<&'a SpaceId>,
    job: Option<&'a QueuedJob>,
) -> Option<SeedConsumer<'a>> {
    match (kind, space, job) {
        (QueueKind::Job, _, Some(job)) => Some(SeedConsumer::Job(job)),
        (QueueKind::Launch, Some(space), _) => Some(SeedConsumer::Launch(space)),
        _ => None,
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
            let spaces = linked.cloned().unwrap_or_else(|| job.space_ids.clone());
            job_work(&job, spaces, conflicting)?
        }
        (QueueKind::Restore, Some(space)) => Work::Restore { space },
        (_, space) => Work::Launch { space },
    })
}

/// What a waiting `job` for `spaces` starts, whose run `conflicting` says
/// is on a PR head that conflicts with its base.
pub fn job_work(
    job: &QueuedJob,
    spaces: Vec<SpaceId>,
    conflicting: Conflicting<'_>,
) -> Result<Work> {
    Ok(Work::Job {
        tier: job_tier(job, conflicting)?,
        run: Some(RunPlace::of(job)),
        spaces,
        default_branch: job.default_branch,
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
