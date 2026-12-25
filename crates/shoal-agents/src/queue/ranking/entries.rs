use shoal_store::State;
use std::collections::HashMap;

use anyhow::{Context, Result};

use crate::{
    forge::ci::runner::{JobRun, Trigger},
    model::QueuedJob,
    queue::state::{Measured, MeasuredKind, OneShotWork, WaitingOneShot},
    state::{QueueKind, QueueState},
};
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::rank::Tier;
use shoal_refs::is_merge_queue_branch;
use shoal_schedule::{
    run_order::RunPlace,
    snapshot::{Entry, PINNED, Work},
};

pub type Conflicting<'a> = &'a dyn Fn(&JobRun) -> Result<bool>;

/// What each consumer awaits is left to the caller.
pub fn waiting(
    state: &State,
    jobs: &HashMap<QueueEntryId, Vec<SpaceId>>,
    conflicting: Conflicting<'_>,
    oneshots: &[WaitingOneShot],
) -> Result<Vec<Entry>> {
    let mut arrived = queued(state, jobs, conflicting)?;
    arrived.extend(oneshots.iter().map(oneshot));
    // A one-shot run joined after the entry it was queued after; the stable
    // sort keeps the order within each kind.
    arrived.sort_by_key(|(joined, _)| *joined);
    Ok(arrived.into_iter().map(|(_, entry)| entry).collect())
}

/// A command that asked an earlier daemon, or a job a machine won from the pool,
/// joined the queue later than it arrived.
pub fn in_arrival_order(mut entries: Vec<Entry>) -> Vec<Entry> {
    entries.sort_by_key(|entry| entry.queued_at);
    (entries.into_iter().enumerate())
        .map(|(arrival, entry)| Entry { arrival, ..entry })
        .collect()
}

/// The sequence number of the queue entry it joined after, as a one-shot run, or
/// that entry's own.
type Joined = (i64, bool);

fn queued(
    state: &State,
    jobs: &HashMap<QueueEntryId, Vec<SpaceId>>,
    conflicting: Conflicting<'_>,
) -> Result<Vec<(Joined, Entry)>> {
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
        let work = work(kind, space, job, jobs.get(&id), conflicting)?;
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
            awaits: Vec::new(),
        };
        entries.push(((seq, false), entry));
    }
    Ok(entries)
}

/// One that serves nothing joined after every queue entry.
fn oneshot(oneshot: &WaitingOneShot) -> (Joined, Entry) {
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
        awaits: Vec::new(),
    };
    ((after, true), entry)
}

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

pub fn oneshot_name(work: &OneShotWork) -> String {
    match work {
        OneShotWork::Review => "review".into(),
        OneShotWork::Measured(measured) => match &measured.kind {
            MeasuredKind::Command(command) => format!("shoal run {command}"),
            MeasuredKind::SeedBuild { cache, .. } => format!("warming {cache}"),
        },
    }
}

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

/// A conflicting PR head must be rebased before it merges, every agent with an
/// open PR waits for the default branch, and every queued PR for the merge
/// queue's candidate.
fn job_tier(job: &QueuedJob, conflicting: Conflicting<'_>) -> Result<Tier> {
    Ok(match &job.run.trigger {
        Trigger::Pull { .. } if conflicting(&job.run)? => Tier::Conflicting,
        Trigger::Pull { .. } => Tier::Checking,
        _ if job.default_branch => Tier::Checking,
        Trigger::Branch(branch) if is_merge_queue_branch(branch) => Tier::Merging,
        _ => Tier::New,
    })
}

#[cfg(test)]
mod tests;
