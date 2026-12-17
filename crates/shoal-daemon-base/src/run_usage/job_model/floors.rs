use super::{JobFloor, Observation};

/// The most floors a model keeps, few enough that a model stays small
/// beside the costs that carry it.
const MOST_FLOORS: usize = 2;

/// What runs stopped past their estimate need at least, each from the jobs
/// it ran on. A whole run clears the floors of as many jobs as it ran or
/// fewer: it says nothing of more jobs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Floors([Kept; MOST_FLOORS]);

/// A floor of `bytes` from `from` jobs on, which a whole run of `until`
/// jobs or more clears. Stops merged into one floor hold from the fewest
/// jobs any ran and clear only past the most. A floor of no bytes is none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Kept {
    from: u32,
    until: u32,
    bytes: u64,
}

impl Kept {
    /// Whether `other` holds wherever and as long as this one does.
    fn covered_by(&self, other: &Self) -> bool {
        other.from <= self.from && other.until >= self.until && other.bytes >= self.bytes
    }

    /// One floor that holds wherever and as long as either does.
    fn merged(self, other: Self) -> Self {
        Self {
            from: self.from.min(other.from),
            until: self.until.max(other.until),
            bytes: self.bytes.max(other.bytes),
        }
    }
}

impl Floors {
    /// The floors `runs` leave, the earliest first: each with the jobs it
    /// ran, where Shoal set them. A stop whose jobs Shoal did not record,
    /// as a lower bound another machine carries, holds from one job.
    pub(super) fn of(runs: impl IntoIterator<Item = (Option<u32>, Observation)>) -> Self {
        let mut floors = Self::default();
        for (jobs, observation) in runs {
            match (observation, jobs) {
                (Observation::AtLeast(bytes), jobs) => floors.stopped(JobFloor {
                    jobs: jobs.unwrap_or(1).max(1),
                    bytes,
                }),
                (Observation::Exact(_), Some(jobs)) => floors.ran(jobs),
                (Observation::Exact(_), None) => {}
            }
        }
        floors
    }

    /// The bytes a run at `jobs` needs at least.
    pub fn at(&self, jobs: u32) -> u64 {
        (self.kept())
            .filter(|floor| floor.from <= jobs)
            .map(|floor| floor.bytes)
            .max()
            .unwrap_or(0)
    }

    fn kept(&self) -> impl Iterator<Item = &Kept> {
        self.0.iter().filter(|floor| floor.bytes > 0)
    }

    fn stopped(&mut self, floor: JobFloor) {
        let added = Kept {
            from: floor.jobs,
            until: floor.jobs,
            bytes: floor.bytes,
        };
        let mut floors: Vec<Kept> = self.kept().copied().chain([added]).collect();
        floors.sort_by_key(|floor| (floor.from, floor.until, floor.bytes));
        floors.dedup();
        let mut kept: Vec<Kept> = (floors.iter())
            .filter(|floor| {
                !(floors.iter()).any(|other| other != *floor && floor.covered_by(other))
            })
            .copied()
            .collect();
        // Past the most floors, the two of the most jobs merge, which only
        // raises what a run needs and keeps each floor as long.
        while kept.len() > MOST_FLOORS {
            let last = kept.pop().expect("more floors than kept");
            let before = kept.pop().expect("more floors than kept");
            kept.push(before.merged(last));
        }
        self.set(kept);
    }

    pub(super) fn ran(&mut self, jobs: u32) {
        let left: Vec<Kept> = (self.kept().copied())
            .filter(|floor| floor.until > jobs)
            .collect();
        self.set(left);
    }

    fn set(&mut self, floors: Vec<Kept>) {
        self.0 = Default::default();
        for (slot, floor) in self.0.iter_mut().zip(floors) {
            *slot = floor;
        }
    }
}

/// The places in `runs`, the earliest first, each with the jobs it ran,
/// of the stops no later whole run of as many jobs or more cleared: those
/// whose floors still hold.
pub(in crate::run_usage) fn uncleared_stops(runs: &[(Option<u32>, Observation)]) -> Vec<usize> {
    let mut most_jobs_since: Option<u32> = None;
    let mut stops = Vec::new();
    for (at, (jobs, observation)) in runs.iter().enumerate().rev() {
        match (observation, jobs) {
            (Observation::AtLeast(_), jobs) => {
                let from = jobs.unwrap_or(1).max(1);
                if most_jobs_since.is_none_or(|most| most < from) {
                    stops.push(at);
                }
            }
            (Observation::Exact(_), Some(jobs)) => {
                most_jobs_since = Some(most_jobs_since.map_or(*jobs, |most| most.max(*jobs)));
            }
            (Observation::Exact(_), None) => {}
        }
    }
    stops.reverse();
    stops
}

impl FromIterator<JobFloor> for Floors {
    /// The floors of runs stopped as `floors` say, in that order.
    fn from_iter<I: IntoIterator<Item = JobFloor>>(floors: I) -> Self {
        let mut kept = Self::default();
        for floor in floors {
            kept.stopped(floor);
        }
        kept
    }
}
