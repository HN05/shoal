//! How many jobs each running build under a jobserver runs.
//! `docs/design/queue.md` gives the rules under Concurrency.
use std::time::Duration;

use shoal_daemon_base::{jobs::JobCost, run_usage::Jobs};
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::runs::{Estimate, Tokens};

use super::timeline::Booking;

/// A job younger than this counts at its key's job cost, since its own
/// memory has yet to grow.
pub const JOB_SHOWS_ITS_SIZE_AFTER: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerJob {
    pub job_cost: u64,
    pub margin: u64,
    pub at_least: u64,
}

impl PerJob {
    pub fn of(estimate: &Estimate, jobs: Jobs, cores: u32) -> Self {
        let margin = estimate.margin.map_or(0, |margin| margin.memory);
        match (jobs.job_cost, jobs.ever_ran_two_jobs) {
            (None, _) => Self::estimate_spread_over_cores(estimate, margin, cores),
            // Its tools read no jobserver, so they run what they choose.
            (Some(cost), Some(false)) => Self {
                job_cost: cost.bytes,
                margin,
                at_least: estimate.memory,
            },
            (Some(cost), _) => Self {
                job_cost: cost.bytes,
                margin,
                at_least: 0,
            },
        }
    }

    /// A CI job's, where it runs under a jobserver and its estimate is
    /// known.
    pub fn of_job(cost: &JobCost, cores: u32) -> Option<Self> {
        Some(Self::of(&cost.estimate?, cost.jobs?, cores))
    }

    /// Without a jobserver, its tools ran a job on each core, so the
    /// estimate covers that many jobs.
    fn estimate_spread_over_cores(estimate: &Estimate, margin: u64, cores: u32) -> Self {
        Self {
            job_cost: estimate.central().div_ceil(u64::from(cores.max(1))),
            margin,
            at_least: estimate.memory,
        }
    }

    pub fn expected(&self, jobs: u32, young_jobs: u32, using: u64) -> u64 {
        let by_jobs = self.job_cost.saturating_mul(u64::from(jobs));
        let young = self.job_cost.saturating_mul(u64::from(young_jobs));
        let expected = by_jobs.max(using.saturating_add(young));
        expected.saturating_add(self.margin).max(self.at_least)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controlled {
    pub per_job: PerJob,
    pub granted: u32,
    pub reported: Tokens,
    pub young_tokens: u32,
    pub using: u64,
    pub ends_in: Option<Duration>,
}

impl Controlled {
    pub fn expected(&self) -> u64 {
        self.expected_with(self.tokens_in_use())
    }

    /// Tokens beyond a smaller grant run jobs until they come back.
    fn tokens_in_use(&self) -> u32 {
        self.granted.max(self.reported.circulating)
    }

    fn expected_with(&self, tokens: u32) -> u64 {
        let young = self.young_tokens.min(tokens);
        self.per_job.expected(1 + tokens, young, self.using)
    }

    fn cost_of_one_more(&self) -> u64 {
        let tokens = self.tokens_in_use() + 1;
        let young = self.young_tokens.min(tokens - 1) + 1;
        let more = self.per_job.expected(1 + tokens, young, self.using);
        more.saturating_sub(self.expected())
    }

    /// Cutting tokens frees nothing now: it frees each job's cost as the
    /// job ends.
    fn freed_by_cutting_to(&self, tokens: u32) -> u64 {
        let by_jobs = |tokens: u32| self.per_job.expected(1 + tokens, 0, 0);
        by_jobs(self.tokens_in_use()).saturating_sub(by_jobs(tokens))
    }

    fn would_run_more(&self) -> bool {
        would_run_more(self.reported, self.granted)
    }
}

pub fn would_run_more(tokens: Tokens, granted: u32) -> bool {
    tokens.wants_more() && tokens.circulating >= granted
}

/// A running build under a jobserver.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Build {
    /// A `shoal run` command or seed build, by its queue entry.
    Run(QueueEntryId),
    /// A CI job, by the space it runs in.
    Job(SpaceId),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobsOfBuilds {
    pub highest_ranked_first: Vec<(Build, Controlled)>,
    pub memory: Memory,
    pub token_cap: u32,
}

impl JobsOfBuilds {
    pub fn grants(&self, room: Room) -> Vec<(Build, u32)> {
        grants(
            &self.highest_ranked_first,
            self.memory,
            room,
            self.token_cap,
        )
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Memory {
    #[default]
    Healthy,
    Warning {
        began: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    /// None while the pass may start no more builds.
    pub free: Option<u64>,
    pub overcommitted: u64,
    pub booking: Option<Booking>,
    pub behind_unestimated: bool,
}

fn grants<K: Clone>(
    builds: &[(K, Controlled)],
    memory: Memory,
    room: Room,
    token_cap: u32,
) -> Vec<(K, u32)> {
    match memory {
        Memory::Warning { began: true } => halved(builds),
        Memory::Warning { began: false } => Vec::new(),
        Memory::Healthy if room.overcommitted > 0 => shed(builds, room.overcommitted),
        Memory::Healthy => grown(builds, room, token_cap),
    }
}

fn halved<K: Clone>(builds: &[(K, Controlled)]) -> Vec<(K, u32)> {
    (builds.iter())
        .filter(|(_, build)| build.granted > 0)
        .map(|(id, build)| (id.clone(), build.granted / 2))
        .collect()
}

/// Tokens an earlier pass cut that have yet to come back cover the
/// overcommit first.
fn shed<K: Clone>(builds: &[(K, Controlled)], overcommitted: u64) -> Vec<(K, u32)> {
    let returning = (builds.iter()).map(|(_, build)| build.freed_by_cutting_to(build.granted));
    let mut overcommitted = overcommitted.saturating_sub(returning.sum());
    let mut changed = Vec::new();
    for (id, build) in builds.iter().rev() {
        let mut granted = build.granted;
        while overcommitted > 0 && granted > 0 {
            let frees = build.freed_by_cutting_to(granted - 1) - build.freed_by_cutting_to(granted);
            if frees == 0 {
                break;
            }
            overcommitted = overcommitted.saturating_sub(frees);
            granted -= 1;
        }
        if granted != build.granted {
            changed.push((id.clone(), granted));
        }
    }
    changed
}

fn grown<K: Clone>(builds: &[(K, Controlled)], mut room: Room, token_cap: u32) -> Vec<(K, u32)> {
    let mut changed = Vec::new();
    for (id, build) in builds {
        if !build.would_run_more() || build.granted >= token_cap {
            continue;
        }
        if take(&mut room, build.cost_of_one_more(), build.ends_in) {
            changed.push((id.clone(), build.granted + 1));
        }
    }
    changed
}

/// A job needs more than its cost free, as a start does, and passes a
/// booking as a build does.
fn take(room: &mut Room, cost: u64, ends_in: Option<Duration>) -> bool {
    if cost == 0 {
        return true;
    }
    let Some(free) = room.free.filter(|free| *free > cost) else {
        return false;
    };
    if room.behind_unestimated {
        return false;
    }
    if let Some(booking) = room.booking.as_mut() {
        let Some(pass) = booking.passes(cost, ends_in) else {
            return false;
        };
        booking.passed(pass);
    }
    room.free = Some(free - cost);
    true
}

#[cfg(test)]
mod tests;
