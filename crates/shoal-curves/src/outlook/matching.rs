//! Which earlier runs a running run resembles, and how far into each it is:
//! a probability for each step of each earlier run, updated as the running
//! one reaches its next step. `docs/design/queue.md` describes it under
//! Forecasts.
use super::track::{Point, ProgramSet, Track};

/// How far the memory of two runs of the same work lies apart at the same
/// point, as a natural logarithm. The matching follows each spread at once,
/// and what the run does tells which fits.
const SPREADS: [f64; 3] = [0.1, 0.3, 0.8];

/// How many steps of an earlier run one step of the running run passes:
/// none while it waits or gets less CPU, several where it goes faster.
const ADVANCES: [f64; 4] = [0.15, 0.6, 0.17, 0.08];

/// The chance in each step that the run goes on elsewhere in the run it
/// resembles, as where it skips or repeats a phase.
const ELSEWHERE: f64 = 0.01;

/// The chance in each step that it goes on as another earlier run does,
/// which lets the matching recover from a wrong match.
const AS_ANOTHER: f64 = 0.01;

/// The chance in each step that it stops resembling every earlier run, and
/// that it resembles one again.
const DEPARTS: f64 = 0.002;
const RETURNS: f64 = 0.02;

/// The chance that a run goes on where an earlier one that it resembles to
/// the end had ended.
const OUTLASTS: f64 = 0.02;

/// The chance that it starts elsewhere than an earlier run did.
const STARTS_ELSEWHERE: f64 = 0.1;

/// The chance that a reading says nothing of the point it was made at.
const STRAY: f64 = 0.05;

/// How likely a reading is of a run that resembles none: any memory from
/// 1 MiB to 1 TiB, any CPU and any programs as likely as another.
const ANY_MEMORY: f64 = 1.0 / 13.8;
const ANY_CPU: f64 = 0.12;
const ANY_PROGRAMS: f64 = 0.3;

/// How far the CPU of runs of the same work lies apart, as a natural
/// logarithm, above and below. A run on a busy machine gets less CPU for
/// the same work, so less tells less.
const CPU_ABOVE: f64 = 0.7;
const CPU_BELOW: f64 = 1.5;

/// How far apart in programs two steps of the same work are, as a share.
const PROGRAMS_APART: f64 = 0.5;

const LEAST_MEMORY: u64 = 1 << 20;
const FEWEST_MILLICORES: u32 = 50;

/// Where in the earlier runs a running run may be.
#[derive(Debug, Clone)]
pub(super) struct Matching {
    /// By spread, then earlier run, then step.
    at: Vec<Vec<Vec<f64>>>,
    /// The chance that the run went on past the last step of each earlier
    /// run, by spread, then earlier run.
    past: Vec<Vec<f64>>,
    /// The chance that it resembles no earlier run.
    unlike: f64,
    steps: usize,
}

/// A step of an earlier run the running one may have reached.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Place {
    pub(super) chance: f64,
    pub(super) run: usize,
    pub(super) step: usize,
}

impl Matching {
    /// A run yet to start, which resembles each earlier run with the chance
    /// `priors` gives it, and none with what they leave of 1.
    pub(super) fn new(tracks: &[Track], priors: &[f64]) -> Self {
        let share = 1.0 / SPREADS.len() as f64;
        let starts = |(track, prior): (&Track, &f64)| {
            let steps = track.points.len();
            let anywhere = prior * share * STARTS_ELSEWHERE / steps as f64;
            let mut at = vec![anywhere; steps];
            at[0] += prior * share * (1.0 - STARTS_ELSEWHERE);
            at
        };
        let runs: Vec<Vec<f64>> = tracks.iter().zip(priors).map(starts).collect();
        Self {
            at: vec![runs; SPREADS.len()],
            past: vec![vec![0.0; tracks.len()]; SPREADS.len()],
            unlike: (1.0 - priors.iter().sum::<f64>()).max(0.0),
            steps: 0,
        }
    }

    /// Follow the run to its next step, where it read `point`.
    pub(super) fn follow(&mut self, tracks: &[Track], priors: &[f64], point: &Point) {
        if self.steps > 0 {
            self.advance(tracks, priors);
        }
        self.steps += 1;
        if point.read {
            self.weigh(tracks, point);
        }
        self.normalize();
    }

    /// Move each chance to where the run may be one step later.
    fn advance(&mut self, tracks: &[Track], priors: &[f64]) {
        let known: f64 = priors.iter().sum();
        let resembling = 1.0 - self.unlike;
        let returns = self.unlike * RETURNS / SPREADS.len() as f64;
        for (runs, past) in self.at.iter_mut().zip(&mut self.past) {
            let of_spread: f64 = runs.iter().flatten().sum();
            let returns = returns + RETURNS * past.iter().sum::<f64>();
            for (((at, past), track), prior) in (runs.iter_mut().zip(past).zip(tracks)).zip(priors)
            {
                *past *= 1.0 - RETURNS - DEPARTS;
                let steps = at.len();
                let share = if known > 0.0 { prior / known } else { 0.0 };
                let elsewhere =
                    ELSEWHERE * at.iter().sum::<f64>() + (AS_ANOTHER * of_spread + returns) * share;
                let mut next = vec![elsewhere / steps as f64; steps];
                let goes_on = 1.0 - ELSEWHERE - AS_ANOTHER - DEPARTS;
                for (from, chance) in at.iter().enumerate() {
                    for (by, advances) in ADVANCES.iter().enumerate() {
                        let chance = chance * goes_on * advances;
                        match next.get_mut(from + by) {
                            Some(reached) => *reached += chance,
                            None if track.whole => *past += chance * OUTLASTS,
                            None => *past += chance,
                        }
                    }
                }
                *at = next;
            }
        }
        self.unlike = self.unlike * (1.0 - RETURNS) + DEPARTS * resembling.max(0.0);
    }

    /// Weigh each chance by how likely `point` is there.
    fn weigh(&mut self, tracks: &[Track], point: &Point) {
        let any = ANY_MEMORY * ANY_CPU * ANY_PROGRAMS;
        for ((runs, past), spread) in self.at.iter_mut().zip(&mut self.past).zip(SPREADS) {
            for ((at, past), track) in runs.iter_mut().zip(past).zip(tracks) {
                for (chance, earlier) in at.iter_mut().zip(&track.points) {
                    *chance *= likelihood(point, earlier, spread);
                }
                // It may go on as the earlier run last did, or in any way.
                let last = track.points.last();
                let goes_on = last.map_or(any, |last| likelihood(point, last, spread));
                *past *= (goes_on + any) / 2.0;
            }
        }
        self.unlike *= any;
    }

    /// Scale the chances to sum to 1. Where none is left, as past the end
    /// of every earlier run, the run resembles none.
    fn normalize(&mut self) {
        let sum = self.at.iter().flatten().flatten().sum::<f64>() + self.unlike();
        if sum <= 0.0 {
            (self.at.iter_mut().flatten().flatten()).for_each(|chance| *chance = 0.0);
            (self.past.iter_mut().flatten()).for_each(|chance| *chance = 0.0);
            self.unlike = 1.0;
            return;
        }
        (self.at.iter_mut().flatten().flatten()).for_each(|chance| *chance /= sum);
        (self.past.iter_mut().flatten()).for_each(|chance| *chance /= sum);
        self.unlike /= sum;
    }

    /// The chance that no earlier run says what comes next.
    pub(super) fn unlike(&self) -> f64 {
        self.unlike + self.past.iter().flatten().sum::<f64>()
    }

    /// The chance that the run resembles the earlier run `run`.
    pub(super) fn resembles(&self, run: usize) -> f64 {
        self.at
            .iter()
            .map(|runs| runs[run].iter().sum::<f64>())
            .sum()
    }

    /// The likeliest places, which hold all but `left_out` of the chance of
    /// all places.
    pub(super) fn places(&self, left_out: f64) -> Vec<Place> {
        let runs = self.at.first().map_or(0, Vec::len);
        let mut places: Vec<Place> = (0..runs)
            .flat_map(|run| (0..self.at[0][run].len()).map(move |step| (run, step)))
            .map(|(run, step)| Place {
                chance: self.at.iter().map(|spread| spread[run][step]).sum(),
                run,
                step,
            })
            .filter(|place| place.chance > 0.0)
            .collect();
        places.sort_by(|one, other| other.chance.total_cmp(&one.chance));
        let enough = places.iter().map(|place| place.chance).sum::<f64>() * (1.0 - left_out);
        let mut held = 0.0;
        places.retain(|place| {
            let wanted = held < enough;
            held += place.chance;
            wanted
        });
        places
    }
}

/// How likely a run reads `point` where a run of the same work read
/// `earlier`, whose memory lies `spread` apart.
fn likelihood(point: &Point, earlier: &Point, spread: f64) -> f64 {
    memory_likelihood(point, earlier, spread)
        * cpu_likelihood(point.millicores, earlier.millicores)
        * programs_likelihood(point.programs, earlier.programs)
}

fn memory_likelihood(point: &Point, earlier: &Point, spread: f64) -> f64 {
    let apart = apart_in_memory(point, earlier);
    (1.0 - STRAY) * (-apart / spread).exp() / (2.0 * spread) + STRAY * ANY_MEMORY
}

/// How far apart the memory of two steps lies, as a natural logarithm. At
/// other jobs the same work may hold as much, or as much more or less as it
/// runs jobs, or anything between.
fn apart_in_memory(point: &Point, earlier: &Point) -> f64 {
    let log = |bytes: u64| (bytes.max(LEAST_MEMORY) as f64).ln();
    let apart = log(point.memory) - log(earlier.memory);
    let (Some(own), Some(other)) = (point.jobs, earlier.jobs) else {
        return apart.abs();
    };
    let by_jobs = f64::from(own.max(1)).ln() - f64::from(other.max(1)).ln();
    let (least, most) = (by_jobs.min(0.0), by_jobs.max(0.0));
    (apart - apart.clamp(least, most)).abs()
}

fn cpu_likelihood(own: Option<u32>, earlier: Option<u32>) -> f64 {
    let (Some(own), Some(earlier)) = (own, earlier) else {
        return ANY_CPU;
    };
    let log = |millicores: u32| f64::from(millicores.max(FEWEST_MILLICORES)).ln();
    let apart = log(own) - log(earlier);
    let spread = if apart > 0.0 { CPU_ABOVE } else { CPU_BELOW };
    let near = (-apart.abs() / spread).exp() / (CPU_ABOVE + CPU_BELOW);
    0.9 * near + 0.1 * ANY_CPU
}

fn programs_likelihood(own: ProgramSet, earlier: ProgramSet) -> f64 {
    if own == 0 || earlier == 0 {
        return ANY_PROGRAMS;
    }
    let shared = f64::from((own & earlier).count_ones()) / f64::from((own | earlier).count_ones());
    (-(1.0 - shared) / PROGRAMS_APART).exp()
}
