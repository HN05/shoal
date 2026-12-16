//! How long until a machine's seed of a repository holds the default
//! branch's tip, by the moves of that branch and the runs of its seed
//! build, as a replay of several machines follows each seed falling
//! behind and catching up.
use std::time::Duration;

use shoal_daemon_base::run_usage::{MEDIAN_WINDOW, median};
use shoal_protocol::{
    placement::snapshot::{SeedDelay, SeedProgress},
    time::UnixTime,
};

/// How far apart the machines of a network see one move of the default
/// branch at most: each syncs it within about a minute.
pub const MOVE_SPREAD: Duration = Duration::from_secs(2 * 60);

/// A run of a seed build, which holds the tip as the build found it when it
/// started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedRun {
    start: UnixTime,
    /// When it ended whole; none while it runs.
    end: Option<UnixTime>,
}

impl SeedRun {
    pub fn building(start: UnixTime) -> Self {
        Self { start, end: None }
    }

    pub fn ended(start: UnixTime, end: UnixTime) -> Self {
        Self {
            start,
            end: Some(end),
        }
    }

    pub fn start(self) -> UnixTime {
        self.start
    }

    /// Whether it runs at `now`.
    fn runs_at(self, now: UnixTime) -> bool {
        self.start <= now && self.end.is_none_or(|end| end > now)
    }

    /// How long it took, where it ended by `now`.
    fn took_by(self, now: UnixTime) -> Option<Duration> {
        let end = self.end.filter(|end| *end <= now)?;
        Some(end.duration_since(self.start))
    }
}

/// The moves of a default branch in `requests`, the times machines queued
/// its seed builds, the earliest first: each request within
/// [`MOVE_SPREAD`] of an earlier move is that move, as another machine saw
/// it.
pub fn moves(mut requests: Vec<UnixTime>) -> Vec<UnixTime> {
    requests.sort();
    let mut moves: Vec<UnixTime> = Vec::new();
    for request in requests {
        if (moves.last()).is_none_or(|last| *last + MOVE_SPREAD < request) {
            moves.push(request);
        }
    }
    moves
}

/// How long at `now` until a seed whose builds ran as `runs` holds the tip
/// of a branch that moved at `moves`, as its machine's capacity report says
/// it; none where it cannot tell.
pub fn seed_delay(runs: &[SeedRun], moves: &[UnixTime], now: UnixTime) -> Option<SeedDelay> {
    progress(runs, moves, now)?.delay(build_time(runs, now), now)
}

/// Where a seed whose builds ran as `runs` stands at `now` against the tip
/// of a branch that moved at `moves`: building while a build runs, current
/// where the latest whole build started after the latest move, and behind
/// otherwise. None before any build started, where the replay cannot tell.
fn progress(runs: &[SeedRun], moves: &[UnixTime], now: UnixTime) -> Option<SeedProgress> {
    let started = || runs.iter().filter(|run| run.start <= now);
    if let Some(since) = started()
        .filter(|run| run.runs_at(now))
        .map(|run| run.start)
        .max()
    {
        return Some(SeedProgress::Building { since });
    }
    let held = started().map(|run| run.start).max()?;
    let tip = moves.iter().rev().find(|moved| **moved <= now);
    Some(match tip {
        Some(tip) if held < *tip => SeedProgress::Behind,
        _ => SeedProgress::Current,
    })
}

/// The median time of the `runs` that ended in the window before `now`
/// that the daemon's medians read.
fn build_time(runs: &[SeedRun], now: UnixTime) -> Option<Duration> {
    let since = now - MEDIAN_WINDOW;
    let mut seconds: Vec<u64> = (runs.iter())
        .filter(|run| run.end.is_some_and(|end| end >= since))
        .filter_map(|run| run.took_by(now))
        .map(|took| took.as_secs())
        .collect();
    if seconds.is_empty() {
        return None;
    }
    seconds.sort_unstable();
    Some(Duration::from_secs(median(&seconds)))
}

#[cfg(test)]
mod tests;
