//! When the updates an idle agent waits for are predicted to arrive, and
//! whether one arrives soon enough to hold the agent's sleep.
//! `docs/design/agent-lifecycle.md#updates-due-soon` gives the rule.
use std::time::Duration;

use shoal_protocol::time::UnixTime;

use crate::model::{EntryWait, HeldBy};
use crate::queue::timeline::remaining;
use crate::state::QueueState;

mod gather;
pub use gather::RunnerJob;

/// How soon an update must be predicted to arrive to hold an idle agent's
/// sleep.
pub const SLEEP_HOLD: Duration = Duration::from_secs(5 * 60);

/// Whether an idle agent whose sleep is due at `now` stays running for an
/// update: one of the `arrivals` its space waits for, each none while
/// unknown, is predicted within [`SLEEP_HOLD`]. An agent `asked_to_sleep`
/// with `shoal sleep` sleeps as it asked.
pub fn holds_sleep(asked_to_sleep: bool, arrivals: &[Option<UnixTime>], now: UnixTime) -> bool {
    let soon = |at: &UnixTime| *at >= now && *at <= now + SLEEP_HOLD;
    !asked_to_sleep && arrivals.iter().flatten().any(soon)
}

/// When a running command that has run for `active` of its own time ends,
/// expected to take `runs_for`; none while how long it takes is unknown,
/// once it ran past that, and while it is paused.
pub fn running_command_end(
    now: UnixTime,
    active: Duration,
    runs_for: Option<Duration>,
    paused: bool,
) -> Option<UnixTime> {
    let left = remaining(runs_for, active).filter(|_| !paused)?;
    Some(now + left)
}

/// When a queued entry starts, as the last admission pass saw its `wait`:
/// at its booking, or at once where nothing held it. None for any other
/// `wait`.
pub fn booked_start(now: UnixTime, wait: Option<&EntryWait>) -> Option<UnixTime> {
    match wait? {
        EntryWait::Next => Some(now),
        EntryWait::Held {
            held_by: HeldBy::Booked { at: Some(at), .. },
            ..
        } => Some((*at).max(now)),
        _ => None,
    }
}

/// When a queued command ends that is expected to take `runs_for` once it
/// starts, as [`booked_start`] says.
pub fn queued_command_end(
    now: UnixTime,
    wait: Option<&EntryWait>,
    runs_for: Option<Duration>,
) -> Option<UnixTime> {
    Some(booked_start(now, wait)? + runs_for?)
}

/// A CI job of a run, as the prediction of the run's end reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CiJob {
    /// When it started or is predicted to start, none while that is
    /// unknown.
    pub starts: Option<UnixTime>,
    /// How long its key's runs take, none for a key Shoal never measured.
    pub runs_for: Option<Duration>,
}

/// When a CI job's entry in this machine's queue starts: one that waits
/// at its booking, as [`booked_start`] says of its `wait`, and one that
/// admission let start at once.
pub fn queued_job_start(
    now: UnixTime,
    queue_state: QueueState,
    wait: Option<&EntryWait>,
) -> Option<UnixTime> {
    match queue_state {
        QueueState::Queued => booked_start(now, wait),
        QueueState::Starting => Some(now),
        QueueState::Failed => None,
    }
}

/// When the last of a CI run's `jobs` ends: each its expected duration
/// after its start. None where any job's end is unknown, including one
/// that ran past it.
pub fn ci_run_end(now: UnixTime, jobs: &[CiJob]) -> Option<UnixTime> {
    let job_end = |job: &CiJob| {
        let starts = job.starts?;
        let left = remaining(job.runs_for, now.duration_since(starts))?;
        Some(starts.max(now) + left)
    };
    let ends: Option<Vec<UnixTime>> = jobs.iter().map(job_end).collect();
    ends?.into_iter().max()
}

#[cfg(test)]
mod tests;
