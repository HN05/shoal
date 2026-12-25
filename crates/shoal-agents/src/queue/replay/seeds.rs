use std::time::Duration;

use shoal_daemon_base::run_usage::{MEDIAN_WINDOW, median};
use shoal_protocol::{
    placement::snapshot::{SeedDelay, SeedProgress},
    time::UnixTime,
};

pub const MOVE_SPREAD: Duration = Duration::from_secs(2 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedRun {
    start: UnixTime,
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

    fn runs_at(self, now: UnixTime) -> bool {
        self.start <= now && self.end.is_none_or(|end| end > now)
    }

    fn took_by(self, now: UnixTime) -> Option<Duration> {
        let end = self.end.filter(|end| *end <= now)?;
        Some(end.duration_since(self.start))
    }
}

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

pub fn seed_delay(runs: &[SeedRun], moves: &[UnixTime], now: UnixTime) -> Option<SeedDelay> {
    progress(runs, moves, now)?.delay(build_time(runs, now), now)
}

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
