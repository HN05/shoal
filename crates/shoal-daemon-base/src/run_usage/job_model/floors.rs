use super::{JobFloor, Observation};

/// The most floors a model keeps, few enough that a model stays small
/// beside the costs that carry it.
const MOST_FLOORS: usize = 2;

/// What runs stopped past their estimate need at least, each from the jobs
/// it ran on, the fewest jobs first and each higher than those before it.
/// A whole run clears the floors of as many jobs as it ran or fewer: it
/// says nothing of more jobs. A floor of no bytes is none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Floors([JobFloor; MOST_FLOORS]);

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
        (self.iter())
            .filter(|floor| floor.jobs <= jobs)
            .map(|floor| floor.bytes)
            .max()
            .unwrap_or(0)
    }

    pub fn iter(&self) -> impl Iterator<Item = &JobFloor> {
        self.0.iter().filter(|floor| floor.bytes > 0)
    }

    fn stopped(&mut self, floor: JobFloor) {
        let mut floors: Vec<JobFloor> = self.iter().copied().chain([floor]).collect();
        floors.sort_by_key(|floor| (floor.jobs, std::cmp::Reverse(floor.bytes)));
        let mut rising: Vec<JobFloor> = Vec::new();
        for floor in floors {
            if floor.bytes > rising.last().map_or(0, |last| last.bytes) {
                rising.push(floor);
            }
        }
        // Past the most floors, the floor of the most jobs holds from the
        // jobs of the one before it, which only raises what fewer jobs need.
        while rising.len() > MOST_FLOORS {
            let last = rising.pop().expect("more floors than kept");
            rising.last_mut().expect("more floors than kept").bytes = last.bytes;
        }
        self.set(rising);
    }

    fn ran(&mut self, jobs: u32) {
        let left: Vec<JobFloor> = self
            .iter()
            .copied()
            .filter(|floor| floor.jobs > jobs)
            .collect();
        self.set(left);
    }

    fn set(&mut self, floors: Vec<JobFloor>) {
        self.0 = Default::default();
        for (slot, floor) in self.0.iter_mut().zip(floors) {
            *slot = floor;
        }
    }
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
