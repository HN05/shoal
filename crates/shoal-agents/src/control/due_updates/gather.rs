use std::collections::{HashMap, HashSet};
use std::time::Duration;

use anyhow::Result;
use shoal_daemon_base::run_usage::{RunKey, expected_memory};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::time::UnixTime;
use shoal_store::State;

use super::{
    CiJob, ci_run_end, holds_sleep, queued_command_end, queued_job_start, running_command_end,
};
use crate::Agents;
use crate::daemon::Daemon;
use crate::model::{EntryWait, QueuedJob};
use crate::queue::state::{OneShotWork, PauseState, WaitingOneShot};
use crate::state::QueueState;

/// A CI job of this machine's runner, by the ID of its queue entry, with
/// when its runner started; none while it waits or starts.
#[derive(Debug, Clone)]
pub struct RunnerJob {
    pub entry: QueueEntryId,
    pub repository: RepositoryId,
    pub job: QueuedJob,
    pub started: Option<UnixTime>,
}

impl Agents {
    /// Whether an update the space `id` waits for is predicted soon enough
    /// at `now` to keep its idle agent running.
    pub(crate) async fn update_holds_sleep(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        now: UnixTime,
    ) -> Result<bool> {
        let claimed = daemon.jobs().claimed_jobs().await?;
        let state = self.store.state();
        let asked_to_sleep = crate::idle_wakes::sleep::current(&state, id).is_some();
        let mut arrivals = self.command_ends(id, now);
        let wait_of = |entry: &QueueEntryId| self.agent_queue.entry_wait(entry);
        let jobs = known_jobs(&state, claimed, wait_of, now);
        arrivals.extend(ci_run_ends(&state, id, &jobs, now));
        Ok(holds_sleep(asked_to_sleep, &arrivals, now))
    }

    /// When each `shoal run` command of the space `id` is predicted to end,
    /// running or queued.
    fn command_ends(&self, id: &SpaceId, now: UnixTime) -> Vec<Option<UnixTime>> {
        let running = (self.agent_queue.running_measured().into_iter())
            .filter(|run| run.space.as_ref() == Some(id))
            .map(|run| {
                let paused = run.pause != PauseState::Running;
                running_command_end(now, run.active, run.runs_for, paused)
            });
        let wait_of = |entry: &QueueEntryId| self.agent_queue.entry_wait(entry);
        let waiting = self.agent_queue.waiting_oneshots();
        let queued = queued_command_ends(id, waiting, wait_of, now);
        running.chain(queued).collect()
    }
}

/// When each queued `shoal run` command of the space `id` among `waiting`
/// ends, as the wait `wait_of` gives says. A paused command's resume
/// predicts nothing, as its run does.
fn queued_command_ends(
    id: &SpaceId,
    waiting: Vec<WaitingOneShot>,
    wait_of: impl Fn(&QueueEntryId) -> Option<EntryWait>,
    now: UnixTime,
) -> Vec<Option<UnixTime>> {
    let serves = |run: &WaitingOneShot| {
        run.serving
            .as_ref()
            .is_some_and(|serving| serving.space == *id)
    };
    (waiting.into_iter())
        .filter(|run| serves(run) && matches!(run.work, OneShotWork::Measured(_)) && !run.resume)
        .map(|run| queued_command_end(now, wait_of(&run.id).as_ref(), run.runs_for))
        .collect()
}

/// A CI job this machine knows.
#[derive(Debug, Clone)]
struct KnownJob {
    repository: RepositoryId,
    job: QueuedJob,
    /// When it started or is predicted to start, none while that is
    /// unknown.
    starts: Option<UnixTime>,
}

/// When each CI run of a PR the space `id` links is predicted to end, from
/// its `jobs` this machine knows.
fn ci_run_ends(
    state: &State,
    id: &SpaceId,
    jobs: &[KnownJob],
    now: UnixTime,
) -> Vec<Option<UnixTime>> {
    let runs_for = |job: &KnownJob| {
        let estimate = expected_memory(state, &job.repository, &RunKey::ci_job(&job.job), None);
        estimate.and_then(|estimate| estimate.runs_for())
    };
    (pr_runs(id, jobs, runs_for).values())
        .map(|jobs| ci_run_end(now, jobs))
        .collect()
}

/// The jobs among `jobs` of each CI run of a PR the space `id` links, each
/// taking what `runs_for` says.
fn pr_runs(
    id: &SpaceId,
    jobs: &[KnownJob],
    runs_for: impl Fn(&KnownJob) -> Option<Duration>,
) -> HashMap<ItemRef, Vec<CiJob>> {
    let mut runs: HashMap<ItemRef, Vec<CiJob>> = HashMap::new();
    let of_pr = |job: &&KnownJob| job.job.run.pull().is_some() && job.job.space_ids.contains(id);
    for job in jobs.iter().filter(of_pr) {
        runs.entry(job.job.run.url.clone())
            .or_default()
            .push(CiJob {
                starts: job.starts,
                runs_for: runs_for(job),
            });
    }
    runs
}

/// The CI jobs this machine knows at `now`, with their starts: the
/// `claimed` ones, which start now until their runner launches, and the
/// entries in its queue, as [`queued_job_start`] says from the wait
/// `wait_of` gives.
fn known_jobs(
    state: &State,
    claimed: Vec<RunnerJob>,
    wait_of: impl Fn(&QueueEntryId) -> Option<EntryWait>,
    now: UnixTime,
) -> Vec<KnownJob> {
    let claimed_entries: HashSet<QueueEntryId> =
        claimed.iter().map(|job| job.entry.clone()).collect();
    let mut known: Vec<KnownJob> = (claimed.into_iter())
        .map(|claim| KnownJob {
            repository: claim.repository,
            job: claim.job,
            starts: Some(claim.started.unwrap_or(now)),
        })
        .collect();
    for queue_state in [QueueState::Queued, QueueState::Starting] {
        for entry in crate::queue::jobs::in_state(state, queue_state, None) {
            if claimed_entries.contains(&entry.id) {
                continue;
            }
            known.push(KnownJob {
                starts: queued_job_start(now, queue_state, wait_of(&entry.id).as_ref()),
                repository: entry.repository,
                job: entry.job,
            });
        }
    }
    known
}

#[cfg(test)]
mod tests;
