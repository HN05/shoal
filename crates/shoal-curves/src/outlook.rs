//! What a run is expected to hold, use and take from now on, from the
//! earlier runs it resembles and its own readings.
//! `docs/design/queue.md` describes the method and its limits under
//! Forecasts.
use std::{sync::Arc, time::Duration};

use crate::{
    curve::Curve,
    profile::{PROFILE_STEP, Profile},
    recording::READ_STEP,
};

mod ahead;
mod demand;
mod finish;
mod lesson;
mod margins;
mod matching;
mod own;
mod quantile;
mod scaling;
mod together;
mod track;

use ahead::{Ahead, Amount, Possible};
pub use demand::{Band, Demand, Pace, Timing};
use finish::Endings;
pub use finish::{Chance, End, Finish};
pub use lesson::{Learned, Lesson};
use margins::Margins;
use matching::{Matching, Place};
use own::Own;
use scaling::{Scaling, Speed};
use track::{Track, Vocabulary, points};

/// The chance with which a run stays within a [`Band`]'s `high` in each
/// step and ends by its [`End`]'s `late`.
pub const HIGH: f64 = 0.9;

const LIKELY: f64 = 0.5;

/// The most steps the matching splits a run into, which bounds what it
/// costs whatever the runs' length.
const MOST_STEPS: u32 = 240;

/// The chance of the unlikeliest places a forecast leaves out.
const LEFT_OUT: f64 = 0.01;

/// How an earlier run relates to the one it helps forecast, the closest
/// first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Relation {
    /// The same command with the same arguments, the same CI job or the
    /// same seed build.
    Same,
    /// The same command where its arguments differ or are unknown.
    Similar,
    /// Another command, job or build of the repository.
    Repository,
}

/// An earlier run a forecast reads.
#[derive(Debug, Clone, Copy)]
pub struct Earlier<'a> {
    pub curve: &'a Curve,
    /// The most memory it held, in bytes, which a run too short for a
    /// reading has in place of a curve.
    pub peak: u64,
    /// How long it ran, its pauses left out.
    pub active: Duration,
    pub paused: Duration,
    /// Whether it ended on its own. One that was stopped or killed ran at
    /// least that long and needed at least that much.
    pub whole: bool,
    pub relation: Relation,
}

/// What a run is expected to do from now on.
#[derive(Debug, Clone)]
pub enum Outlook {
    /// Neither an earlier run nor the run's own readings say enough. A run
    /// yet to start is unfamiliar without a run of its command.
    Unfamiliar,
    Expected(Expected),
}

/// The expected course of a run, at any number of jobs.
#[derive(Debug, Clone)]
pub struct Expected {
    tracks: Arc<[Track]>,
    places: Vec<Place>,
    /// The run's own readings and the chance that only they tell, none for
    /// a run yet to start.
    own: Option<(Own, f64)>,
    scaling: Scaling,
    margins: Margins,
    step: Duration,
    evidence: Evidence,
}

/// What a forecast rests on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Evidence {
    /// How the runs it reads most relate to the run, none where it reads
    /// the run's own readings alone.
    pub relation: Option<Relation>,
    /// How many earlier runs it counts where the run is now, each by its
    /// share: one run that outweighs the others counts little more than
    /// one. The fewer, the less often [`End::late`] holds.
    pub runs: f64,
    /// The chance that the run resembles none of them.
    pub unlike: f64,
}

/// Follows a run, from before it starts, against earlier runs.
#[derive(Debug, Clone)]
pub struct Follower {
    tracks: Arc<[Track]>,
    relations: Arc<[Relation]>,
    names: Arc<Vocabulary>,
    /// The chance that the run resembles each earlier one, before it starts.
    priors: Vec<f64>,
    scaling: Scaling,
    margins: Margins,
    /// How long each step of the matching lasts.
    step: Duration,
    matching: Matching,
    own: Own,
    /// How many of the run's steps it followed.
    followed: usize,
}

/// Follows a run without earlier ones.
impl Default for Follower {
    fn default() -> Self {
        Self::new(&[], &Learned::default())
    }
}

impl Follower {
    /// A forecast of a run yet to start, from `earlier` runs and what
    /// earlier forecasts `learned`.
    pub fn new(earlier: &[Earlier<'_>], learned: &Learned) -> Self {
        let longest = earlier.iter().map(|run| run.active).max();
        let step = step_for(longest.unwrap_or_default());
        let names = Vocabulary::shared_by(earlier.iter().map(|run| run.curve));
        let tracks: Vec<Track> = (earlier.iter())
            .map(|run| Track::of(run, step, &names))
            .collect();
        let relations: Vec<Relation> = earlier.iter().map(|run| run.relation).collect();
        let priors = learned.priors(&relations);
        Self {
            matching: Matching::new(&tracks, &priors),
            scaling: Scaling::of(&tracks),
            tracks: tracks.into(),
            relations: relations.into(),
            names: names.into(),
            priors,
            margins: learned.margins(),
            step,
            own: Own::default(),
            followed: 0,
        }
    }

    /// Match the steps the run completed since, of its curve `so_far` with
    /// `paused` of its time spent paused.
    pub fn follow(&mut self, so_far: &Curve, paused: Duration) {
        let points = points(so_far, paused, self.step, &self.names);
        // The last step may still be filling.
        let complete = points.len().saturating_sub(1);
        for point in points.get(self.followed..complete).unwrap_or_default() {
            self.matching.follow(&self.tracks, &self.priors, point);
        }
        if complete > self.followed {
            self.own = Own::latest(&points[..complete]);
            self.followed = complete;
        }
    }

    /// What the run is expected to do from now on.
    pub fn outlook(&self) -> Outlook {
        let started = self.followed > 0;
        let unlike = self.matching.unlike();
        let evidence = self.evidence();
        let familiar = match started {
            false => self.relations.iter().any(foretells),
            true => unlike <= LIKELY || self.own.suffices(),
        };
        if !familiar {
            return Outlook::Unfamiliar;
        }
        Outlook::Expected(Expected {
            tracks: self.tracks.clone(),
            places: self.places(),
            own: started.then(|| (self.own.clone(), unlike)),
            scaling: self.scaling,
            margins: self.margins,
            step: self.step,
            evidence,
        })
    }

    /// Where the run may be in the earlier ones: before it starts, at the
    /// start of each that foretells it.
    fn places(&self) -> Vec<Place> {
        if self.followed > 0 {
            return self.matching.places(LEFT_OUT);
        }
        let runs = self.relations.iter().zip(&self.priors).enumerate();
        runs.filter(|(_, (relation, _))| foretells(relation))
            .map(|(run, (_, prior))| Place {
                chance: *prior,
                run,
                step: 0,
            })
            .collect()
    }

    fn evidence(&self) -> Evidence {
        let shares: Vec<(Relation, f64)> = (self.relations.iter().enumerate())
            .map(|(run, relation)| (*relation, self.matching.resembles(run)))
            .collect();
        let of = |wanted: Relation| {
            let shares = shares.iter().filter(|(relation, _)| *relation == wanted);
            shares.map(|(_, share)| share).sum::<f64>()
        };
        let relations = [Relation::Same, Relation::Similar, Relation::Repository];
        let sum: f64 = relations.into_iter().map(of).sum();
        let squares: f64 = shares.iter().map(|(_, share)| share * share).sum();
        Evidence {
            relation: (relations.into_iter().filter(|_| sum > 0.0))
                .max_by(|one, other| of(*one).total_cmp(&of(*other)).then(other.cmp(one))),
            runs: if squares > 0.0 {
                sum * sum / squares
            } else {
                0.0
            },
            unlike: self.matching.unlike(),
        }
    }
}

/// Whether an earlier run of `relation` says anything of a run before it
/// starts. Other work of the repository says something only once the run
/// turns out to resemble it.
fn foretells(relation: &Relation) -> bool {
    *relation < Relation::Repository
}

/// The length of the matching's steps for runs of at most `longest`.
fn step_for(longest: Duration) -> Duration {
    let seconds = longest.as_secs().div_ceil(u64::from(MOST_STEPS));
    READ_STEP.max(Duration::from_secs(seconds))
}

impl Expected {
    /// What the run uses in each step ahead for as long as it runs, at
    /// `jobs`. At more jobs than the earlier runs ran, where none shows
    /// what jobs cost, each amount grows with them. At fewer it stays.
    pub fn demand(&self, jobs: u32) -> Demand {
        let ahead = Ahead::at(&self.possible(), Some(jobs));
        let memory = self.band(&ahead, Amount::Memory);
        Demand {
            memory: memory.unwrap_or_else(|| Band {
                likely: Profile::default(),
                high: Profile::default(),
            }),
            millicores: self.band(&ahead, Amount::Cpu),
        }
    }

    /// When the run ends at `jobs`. Where none of the earlier runs shows
    /// what jobs save, more of them end it no sooner, and fewer may take as
    /// much longer as they are fewer.
    pub fn end(&self, jobs: u32) -> End {
        let likely = self.endings(jobs, |speed| speed.likely);
        let late = self.endings(jobs, |speed| speed.slowest).ended_by(HIGH);
        let margin = 1.0 + self.margins.timing;
        End {
            likely: likely.ended_by(LIKELY),
            late: late
                .and_then(|late| Duration::try_from_secs_f64(late.as_secs_f64() * margin).ok()),
        }
    }

    /// The chance that the run finishes within any time at `jobs`.
    pub fn finish(&self, jobs: u32) -> Finish {
        Finish::new(
            self.endings(jobs, |speed| speed.slowest),
            self.endings(jobs, |speed| speed.fastest),
        )
    }

    fn endings(&self, jobs: u32, at: impl Fn(&Speed) -> f64) -> Endings {
        let ahead = Ahead::at(&self.possible(), Some(jobs));
        let unknown = self.own.as_ref().map_or(0.0, |(_, unlike)| *unlike);
        Endings::new(ahead.endings(at, self.step), unknown)
    }

    /// When what is expected in the step `step` ahead may come, which is
    /// the time [`Band::high`] leaves room for it.
    pub fn timing(&self, jobs: u32, step: usize) -> Timing {
        let ahead = Ahead::at(&self.possible(), Some(jobs));
        // The steps of the courses that the step ahead spans.
        let spanned = PROFILE_STEP.div_duration_f64(self.step);
        let first = (step as f64 * spanned) as usize + 1;
        let last = ((step as f64 + 1.0) * spanned).ceil() as usize;
        let (first, _) = ahead.leads(first, self.margins.timing);
        let (_, last) = ahead.leads(last.max(first), self.margins.timing);
        let after = |leads: usize| {
            let leads = u32::try_from(leads).unwrap_or(u32::MAX);
            self.step.saturating_mul(leads)
        };
        Timing {
            earliest: after(first - 1),
            latest: last.map(after),
        }
    }

    pub fn evidence(&self) -> Evidence {
        self.evidence
    }

    fn possible(&self) -> Possible<'_> {
        Possible {
            tracks: &self.tracks,
            places: &self.places,
            started: self.own.is_some(),
            own: self.own.as_ref().map(|(own, unlike)| (own, *unlike)),
            scaling: self.scaling,
        }
    }

    /// `amount` in each step ahead; none where no run read it.
    fn band(&self, ahead: &Ahead<'_>, amount: Amount) -> Option<Band> {
        let steps: Vec<_> = (1..=ahead.steps().max(1))
            .map_while(|lead| ahead.amount(amount, lead, self.margins))
            .collect();
        let last = steps.last()?;
        // A run that outlasts what the evidence tells may still do anything
        // it was expected to do on the way there.
        let most = steps.iter().map(|step| step.high).fold(0.0, f64::max);
        let profile = |values: Vec<f64>, after: f64| {
            let values = values.into_iter().map(|value| value.ceil() as u64);
            Profile::of_steps(values, self.step, after.ceil() as u64)
        };
        Some(Band {
            likely: profile(steps.iter().map(|step| step.likely).collect(), last.likely),
            high: profile(steps.iter().map(|step| step.high).collect(), most),
        })
    }
}

#[cfg(test)]
mod tests;
