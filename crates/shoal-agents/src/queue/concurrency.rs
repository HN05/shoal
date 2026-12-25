//! How many jobs each build runs, under a jobserver or as it starts.
//! `docs/design/queue.md` gives the rules under Concurrency and
//! Concurrency at start.
use std::{collections::HashMap, time::Duration};

use shoal_daemon_base::{
    jobs::JobCost,
    run_usage::{JobModel, Jobs},
};
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::{
    rank::Band,
    runs::{Estimate, Tokens},
};

use super::timeline::Booking;

/// A job younger than this counts at its key's job cost, since its own
/// memory has yet to grow.
pub const JOB_SHOWS_ITS_SIZE_AFTER: Duration = Duration::from_secs(60);

/// What a build is expected to hold at each number of jobs. With a model,
/// its key's runs at known jobs say what each number up to the most they
/// ran holds, and each job past it costs `job_cost`. Without one, each job
/// costs `job_cost` and the build holds `margin` more and `at_least`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerJob {
    pub job_cost: u64,
    pub margin: u64,
    pub at_least: u64,
    pub model: Option<JobModel>,
    /// What a running build's prediction says of it from now on.
    pub prediction: Option<shoal_curves::Prediction>,
}

impl PerJob {
    /// A build that holds `job_cost` for each job, with `margin` more and
    /// no less than `at_least`.
    pub fn flat(job_cost: u64, margin: u64, at_least: u64) -> Self {
        Self {
            job_cost,
            margin,
            at_least,
            model: None,
            prediction: None,
        }
    }

    pub fn of(estimate: &Estimate, jobs: Jobs, cores: u32) -> Self {
        let margin = estimate.margin.map_or(0, |margin| margin.memory);
        let jobs = jobs.capped_at(estimate.central());
        let job_cost = (jobs.job_cost).map(|cost| cost.bytes);
        let per_job = match (job_cost, jobs.reads_fifo, jobs.model) {
            (None, ..) => Self::estimate_spread_over_cores(estimate, margin, cores),
            // Its runs say what it holds at the jobs they ran, whether or
            // not its tools read the jobserver.
            (Some(cost), _, Some(model)) => Self {
                model: Some(model),
                ..Self::flat(cost, 0, 0)
            },
            // Its tools read no jobserver, so they run what they choose.
            (Some(cost), Some(false), None) => Self::flat(cost, margin, estimate.memory),
            (Some(cost), ..) => Self::flat(cost, margin, 0),
        };
        Self {
            prediction: jobs.prediction,
            ..per_job
        }
    }

    /// What a running build costs from now on once `prediction` predicts
    /// it: what [`Self::count`] says with the prediction, never more than
    /// without it.
    pub fn predicted(self, prediction: &shoal_curves::Prediction) -> Self {
        Self {
            prediction: Some(*prediction),
            ..self
        }
    }

    /// A CI job's, where it runs under a jobserver and its estimate is
    /// known.
    /// A running job its prediction counts at less than its estimate
    /// counts by its jobs at no less than that prediction.
    pub fn of_job(cost: &JobCost, cores: u32) -> Option<Self> {
        let per_job = Self::of(&cost.estimate?, cost.jobs?, cores);
        Some(match cost.predicted_floor {
            Some(floor) => Self {
                at_least: per_job.at_least.min(floor),
                ..per_job
            },
            None => per_job,
        })
    }

    /// Without a jobserver, its tools ran a job on each core, so the
    /// estimate covers that many jobs.
    fn estimate_spread_over_cores(estimate: &Estimate, margin: u64, cores: u32) -> Self {
        let job_cost = estimate.central().div_ceil(u64::from(cores.max(1)));
        Self::flat(job_cost, margin, estimate.memory)
    }

    /// What it holds at `jobs`, `young_jobs` of them younger than
    /// [`JOB_SHOWS_ITS_SIZE_AFTER`], while it holds `using` bytes.
    pub fn expected(&self, jobs: u32, young_jobs: u32, using: u64) -> u64 {
        self.count(jobs, young_jobs, using).memory
    }

    /// What it counts at `jobs`, `young_jobs` of them young, while it holds
    /// `using` bytes: by its prediction where that counts less than its
    /// key's runs do at the same jobs, else by those runs. A prediction thus
    /// only ever lowers a count, and neither count is below `using`.
    pub fn count(&self, jobs: u32, young_jobs: u32, using: u64) -> Count {
        let unpredicted = self.count_by(None, (jobs, young_jobs, using));
        match &self.prediction {
            Some(prediction) => {
                let predicted = self.count_by(Some(prediction), (jobs, young_jobs, using));
                std::cmp::min_by_key(predicted, unpredicted, |count| count.memory)
            }
            None => unpredicted,
        }
    }

    /// What admission counts it at for `jobs`, none without a model: as
    /// [`JobModel::counted`] says, unless a prediction lowers it.
    pub fn counted(&self, jobs: u32) -> Option<u64> {
        self.model.map(|_| self.expected(jobs.max(1), 0, 0))
    }

    /// What it adds for how far its predictions miss at `jobs`, in the
    /// count [`Self::count`] chooses while it holds nothing.
    pub fn margin(&self, jobs: u32) -> u64 {
        self.count(jobs, 0, 0).margin
    }

    /// Its count by its key's runs, lowered by `prediction` where there is
    /// one.
    fn count_by(
        &self,
        prediction: Option<&shoal_curves::Prediction>,
        (jobs, young_jobs, using): (u32, u32, u64),
    ) -> Count {
        let central = |jobs: u32| self.central(prediction, jobs);
        let by_jobs = central(jobs);
        let young = by_jobs.saturating_sub(central(jobs.saturating_sub(young_jobs)));
        let expected = by_jobs.max(using.saturating_add(young));
        let margin = self.margin_by(prediction, jobs);
        let at_least = self
            .at_least_by(prediction)
            .max(self.floor(prediction, jobs));
        Count {
            memory: expected.saturating_add(margin).max(at_least),
            margin,
        }
    }

    /// What it is predicted to hold at `jobs` before its margin: each job
    /// at no more than `prediction` says.
    fn central(&self, prediction: Option<&shoal_curves::Prediction>, jobs: u32) -> u64 {
        let job_cost = prediction.map_or(self.job_cost, |prediction| {
            prediction.per_unit.min(self.job_cost)
        });
        let by_jobs = match &self.model {
            Some(model) => model.central(jobs, job_cost),
            None => job_cost.saturating_mul(u64::from(jobs)),
        };
        match prediction {
            Some(prediction) => by_jobs.min(prediction.per_unit.saturating_mul(u64::from(jobs))),
            None => by_jobs,
        }
    }

    /// What it adds for how far its predictions miss at `jobs`: its
    /// prediction's margin once its key's predicted runs say how far
    /// those miss, else its key's runs' margin.
    fn margin_by(&self, prediction: Option<&shoal_curves::Prediction>, jobs: u32) -> u64 {
        let margin = (self.model).map_or(self.margin, |model| model.margin(jobs));
        prediction.map_or(margin, |prediction| prediction.margin(margin))
    }

    /// Its whole estimate as a floor, no more than one job at `prediction`
    /// with its margin.
    fn at_least_by(&self, prediction: Option<&shoal_curves::Prediction>) -> u64 {
        match prediction {
            Some(prediction) => (self.at_least).min(prediction.memory(1, self.margin)),
            None => self.at_least,
        }
    }

    /// What runs stopped at `jobs` or fewer say it needs at least, no more
    /// than `prediction` with its margin.
    fn floor(&self, prediction: Option<&shoal_curves::Prediction>, jobs: u32) -> u64 {
        let floor = (self.model).map_or(0, |model| model.floors.at(jobs));
        match prediction {
            Some(prediction) => {
                let predicted = prediction.per_unit.saturating_mul(u64::from(jobs.max(1)));
                floor.min(predicted.saturating_add(self.margin_by(Some(prediction), jobs)))
            }
            None => floor,
        }
    }
}

/// What admission counts a build at, and the part of it for how far its
/// predictions miss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Count {
    pub memory: u64,
    pub margin: u64,
}

/// A running build whose jobs Shoal sets: through its jobserver's tokens,
/// as its tools started with, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controlled {
    pub per_job: PerJob,
    pub jobserver: bool,
    pub granted: u32,
    pub reported: Tokens,
    /// The jobs its tools run from its start to its end, none where it
    /// took no concurrency at its start.
    pub at_start: u32,
    pub young_jobs: u32,
    pub using: u64,
    pub ends_in: Option<Duration>,
}

impl Controlled {
    pub fn expected(&self) -> u64 {
        self.expected_with(self.tokens_in_use(), self.young_jobs)
    }

    /// What [`Controlled::expected`] adds for how far its predictions miss.
    pub fn margin(&self) -> u64 {
        let jobs = self.jobs_with(self.tokens_in_use());
        let young = self.young_jobs.min(jobs);
        self.per_job.count(jobs, young, self.using).margin
    }

    /// Whether it gives back tokens beyond its grant as its jobs end, which
    /// frees memory without losing work. Tokens below the jobs it started
    /// with free none.
    pub fn sheds(&self) -> bool {
        self.freed_by_cutting_to(self.granted) > 0
    }

    /// The jobs it runs now.
    pub fn jobs(&self) -> u32 {
        self.jobs_with(self.tokens_in_use())
    }

    /// Tokens beyond a smaller grant run jobs until they come back.
    fn tokens_in_use(&self) -> u32 {
        self.granted.max(self.reported.circulating)
    }

    fn jobs_with(&self, tokens: u32) -> u32 {
        (1 + tokens).max(self.at_start)
    }

    fn expected_with(&self, tokens: u32, young: u32) -> u64 {
        let jobs = self.jobs_with(tokens);
        self.per_job.expected(jobs, young.min(jobs), self.using)
    }

    /// A token below the jobs it started with costs nothing more.
    fn cost_of_one_more(&self) -> u64 {
        let tokens = self.tokens_in_use();
        if self.jobs_with(tokens + 1) == self.jobs_with(tokens) {
            return 0;
        }
        let more = self.expected_with(tokens + 1, self.young_jobs + 1);
        more.saturating_sub(self.expected())
    }

    /// Cutting tokens frees nothing now: it frees each job's cost as the
    /// job ends.
    fn freed_by_cutting_to(&self, tokens: u32) -> u64 {
        let by_jobs = |tokens: u32| self.per_job.expected(self.jobs_with(tokens), 0, 0);
        by_jobs(self.tokens_in_use()).saturating_sub(by_jobs(tokens))
    }

    fn would_run_more(&self) -> bool {
        self.jobserver && would_run_more(self.reported, self.granted)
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
    /// The band each running build ranks in, where it ranks in one.
    pub bands: HashMap<Build, Band>,
    /// The waiting builds whose tools take their concurrency as they
    /// start.
    pub starting: Vec<(QueueEntryId, Starting)>,
    pub memory: Memory,
    pub token_cap: u32,
}

/// A waiting build whose tools take their concurrency as it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Starting {
    pub per_job: PerJob,
    pub runs_for: Option<Duration>,
}

/// What a pass gives the builds' jobs: the running builds' tokens, and the
/// jobs each build it `admitted` with concurrency at its start runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grants {
    pub tokens: Vec<(Build, u32)>,
    pub at_start: Vec<(QueueEntryId, u32)>,
}

impl JobsOfBuilds {
    /// The running `builds`, highest ranked first, under the `memory`
    /// reading, and the waiting builds `starting` with jobs at their start.
    pub fn new(
        builds: Vec<(Build, Controlled)>,
        (memory, starting): (Memory, Vec<(QueueEntryId, Starting)>),
    ) -> Self {
        Self {
            highest_ranked_first: builds,
            bands: HashMap::new(),
            starting,
            memory,
            token_cap: crate::capacity::cores().saturating_sub(1),
        }
    }

    /// The builds start in the order the pass `admitted` them, with the
    /// room the running builds' tokens leave. A pass that adds no tokens
    /// starts each at one job.
    pub fn grants(&self, mut room: Room, admitted: &[QueueEntryId]) -> Grants {
        let builds = &self.highest_ranked_first;
        let booked = room.booked_band;
        let keeps_rank = |build: &Build| ranks_with_booked(self.bands.get(build), booked);
        let tokens = tokens(
            builds,
            self.memory,
            &mut room,
            (self.token_cap, &keeps_rank),
        );
        let grows = self.memory == Memory::Healthy && room.overcommitted == 0;
        let mut at_start = Vec::new();
        for id in admitted {
            let Some((_, starting)) = self.starting.iter().find(|(starting, _)| starting == id)
            else {
                continue;
            };
            let jobs = match grows {
                true => jobs_at_start(starting, &mut room, self.token_cap + 1),
                false => 1,
            };
            at_start.push((id.clone(), jobs));
        }
        Grants { tokens, at_start }
    }
}

/// Its admission took the room of its first job. Each job more takes the
/// room a token would, as young as the run.
fn jobs_at_start(starting: &Starting, room: &mut Room, most: u32) -> u32 {
    let expected = |jobs: u32| starting.per_job.expected(jobs, jobs, 0);
    let mut jobs = 1;
    while jobs < most {
        let cost = expected(jobs + 1).saturating_sub(expected(jobs));
        if !take(room, cost, Booked::Passes(starting.runs_for)) {
            break;
        }
        jobs += 1;
    }
    jobs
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
    /// The band of the build `booking` books, which a running build of
    /// that band or above passes.
    pub booked_band: Option<Band>,
    pub behind_unestimated: bool,
}

/// Whether a running build in `band` ranks with or above the booked
/// build, in `booked`: running work goes before waiting work of its band,
/// so its jobs take memory the booked build waits for, as its own memory
/// does. The booked build then waits at most until those builds end,
/// since no build starts past its booking.
fn ranks_with_booked(band: Option<&Band>, booked: Option<Band>) -> bool {
    matches!((band, booked), (Some(band), Some(booked)) if *band >= booked)
}

fn tokens<K: Clone>(
    builds: &[(K, Controlled)],
    memory: Memory,
    room: &mut Room,
    (token_cap, keeps_rank): (u32, &dyn Fn(&K) -> bool),
) -> Vec<(K, u32)> {
    match memory {
        Memory::Warning { began: true } => halved(builds),
        Memory::Warning { began: false } => Vec::new(),
        Memory::Healthy if room.overcommitted > 0 => shed(builds, room.overcommitted),
        Memory::Healthy => grown(builds, room, (token_cap, keeps_rank)),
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
            // A floor can make several grants cost alike, so the cut passes
            // over those to the first that frees anything.
            let freed = build.freed_by_cutting_to(granted);
            let Some(lower) = (0..granted)
                .rev()
                .find(|lower| build.freed_by_cutting_to(*lower) > freed)
            else {
                break;
            };
            overcommitted = overcommitted.saturating_sub(build.freed_by_cutting_to(lower) - freed);
            granted = lower;
        }
        if granted != build.granted {
            changed.push((id.clone(), granted));
        }
    }
    changed
}

/// A build that `keeps_rank` over the booked build grows past its
/// booking.
fn grown<K: Clone>(
    builds: &[(K, Controlled)],
    room: &mut Room,
    (token_cap, keeps_rank): (u32, &dyn Fn(&K) -> bool),
) -> Vec<(K, u32)> {
    let mut changed = Vec::new();
    for (id, build) in builds {
        if !build.would_run_more() || build.granted >= token_cap {
            continue;
        }
        let booked = match keeps_rank(id) {
            true => Booked::KeepsRank(build.ends_in),
            false => Booked::Passes(build.ends_in),
        };
        if take(room, build.cost_of_one_more(), booked) {
            changed.push((id.clone(), build.granted + 1));
        }
    }
    changed
}

/// How a job meets the booking of the build that waits for memory: it
/// passes it as a build ranked below it does, or its build ranks with or
/// above the booked one, which leaves the booked build less beside it
/// where it runs past the booking. Either ends in the time given.
#[derive(Debug, Clone, Copy)]
enum Booked {
    Passes(Option<Duration>),
    KeepsRank(Option<Duration>),
}

/// A job needs more than its cost free, as a start does, and passes a
/// booking as a build does, unless its build ranks with or above the
/// booked one.
fn take(room: &mut Room, cost: u64, booked: Booked) -> bool {
    if cost == 0 {
        return true;
    }
    let Some(free) = room.free.filter(|free| *free > cost) else {
        return false;
    };
    if room.behind_unestimated {
        return false;
    }
    let ends_in = match booked {
        Booked::Passes(ends_in) => ends_in,
        Booked::KeepsRank(ends_in) => {
            if let Some(booking) = room.booking.as_mut() {
                booking.outlasted_by(cost, ends_in);
            }
            room.free = Some(free - cost);
            return true;
        }
    };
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
