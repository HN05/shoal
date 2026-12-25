use std::time::Duration;

use shoal_protocol::time::UnixTime;

use crate::model::{EntryWait, HeldBy};
use crate::queue::timeline::remaining;
use crate::state::QueueState;

mod gather;
pub use gather::RunnerJob;

pub const SLEEP_HOLD: Duration = Duration::from_secs(5 * 60);

pub fn holds_sleep(asked_to_sleep: bool, arrivals: &[Option<UnixTime>], now: UnixTime) -> bool {
    let soon = |at: &UnixTime| *at >= now && *at <= now + SLEEP_HOLD;
    !asked_to_sleep && arrivals.iter().flatten().any(soon)
}

/// `None` while how long the command takes is unknown, once it ran past that,
/// and while it is paused.
pub fn running_command_end(
    now: UnixTime,
    active: Duration,
    runs_for: Option<Duration>,
    paused: bool,
) -> Option<UnixTime> {
    let left = remaining(runs_for, active).filter(|_| !paused)?;
    Some(now + left)
}

/// `None` for a wait that is neither booked nor free of holds.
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

pub fn queued_command_end(
    now: UnixTime,
    wait: Option<&EntryWait>,
    runs_for: Option<Duration>,
) -> Option<UnixTime> {
    Some(booked_start(now, wait)? + runs_for?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CiJob {
    pub starts: Option<UnixTime>,
    pub runs_for: Option<Duration>,
}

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

/// `None` where any job's end is unknown, including one that ran past it.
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
