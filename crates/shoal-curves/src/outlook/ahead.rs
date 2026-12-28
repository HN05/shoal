//! What each earlier run a run may resemble did from the point it reached,
//! and the run's own readings where it resembles none.
use std::{ops::Range, time::Duration};

use super::{
    HIGH, LIKELY,
    finish::{Ending, EndingKind},
    margins::Margins,
    matching::Place,
    own::{Own, Usual},
    quantile::quantile,
    scaling::{Scaling, Speed, amount},
    track::{Point, Track},
};

/// The run's possible courses from now on, at some number of jobs.
pub(super) struct Ahead<'a> {
    courses: Vec<Course<'a>>,
    /// The run's own readings, with the chance that only they tell.
    own: Option<(&'a Own, f64)>,
    own_scale: Amounts,
}

/// One earlier run from the step the run reached in it.
struct Course<'a> {
    track: &'a Track,
    chance: f64,
    /// How many of its steps the run has done.
    done: usize,
    speed: Speed,
    scaling: Scaling,
    jobs: Option<u32>,
}

#[derive(Debug, Clone, Copy)]
struct Amounts {
    memory: f64,
    cpu: f64,
}

/// What a run holds or uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Amount {
    Memory,
    Cpu,
}

impl Amount {
    fn of(self, point: &Point) -> Option<f64> {
        match self {
            Self::Memory => Some(point.memory as f64),
            Self::Cpu => point.millicores.map(f64::from),
        }
    }
}

/// An amount in a step ahead.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct InStep {
    pub(super) likely: f64,
    pub(super) high: f64,
}

/// What a run may do from now on.
pub(super) struct Possible<'a> {
    pub(super) tracks: &'a [Track],
    pub(super) places: &'a [Place],
    /// Whether the run started, so it has done the step it is placed in.
    pub(super) started: bool,
    pub(super) own: Option<(&'a Own, f64)>,
    pub(super) scaling: Scaling,
}

impl<'a> Ahead<'a> {
    /// The courses of `possible` at `jobs`, or where none are given at the
    /// jobs each earlier run ran.
    pub(super) fn at(possible: &Possible<'a>, jobs: Option<u32>) -> Self {
        let scaling = possible.scaling;
        let course = |place: &Place| {
            let track = &possible.tracks[place.run];
            let ran = track.points[place.step].jobs;
            Course {
                track,
                chance: place.chance,
                done: place.step + usize::from(possible.started),
                speed: jobs.map_or(Speed::SAME, |jobs| Speed::at(scaling.cpu, jobs, ran)),
                scaling,
                jobs,
            }
        };
        let courses: Vec<Course<'_>> = possible.places.iter().map(course).collect();
        let goes_on = |course: &Course<'_>| course.done < course.track.points.len();
        let any_goes_on = courses.iter().any(goes_on);
        let own_jobs = possible.own.and_then(|(own, _)| own.jobs());
        let own_amount = |exponent| jobs.map_or(1.0, |jobs| amount(exponent, jobs, own_jobs));
        Self {
            courses,
            // Its own readings alone tell where every course has ended.
            // Else a chance too small to pass `HIGH` tells nothing.
            own: (possible.own)
                .filter(|(_, chance)| !any_goes_on || *chance > 1.0 - HIGH)
                .map(|(own, chance)| (own, chance.max(f64::MIN_POSITIVE))),
            own_scale: Amounts {
                memory: own_amount(scaling.memory),
                cpu: own_amount(scaling.cpu),
            },
        }
    }

    /// The first and the last step ahead for which [`Self::high`] counts
    /// what a course likely does in the step `lead` ahead. There is no last
    /// where it still counts at the end of what the courses tell, since
    /// anything expected until then may come later still.
    pub(super) fn leads(&self, lead: usize, timing: f64) -> (usize, Option<usize>) {
        let steps = self.steps();
        if lead > steps {
            return (lead, None);
        }
        let (mut first, mut last) = (lead, lead);
        for course in &self.courses {
            let likely = course.likely_step(lead);
            if likely >= course.track.points.len() {
                continue;
            }
            let counts = |lead: &usize| course.around(*lead, timing).contains(&likely);
            first = first.min((1..lead).find(counts).unwrap_or(lead));
            last = last.max((lead..=steps).rev().find(counts).unwrap_or(lead));
        }
        (first, (last < steps).then_some(last))
    }

    /// How many steps ahead the courses tell apart.
    pub(super) fn steps(&self) -> usize {
        let courses = self.courses.iter().map(|course| {
            let left = course.track.points.len().saturating_sub(course.done);
            (left as f64 / course.speed.slowest).ceil() as usize
        });
        let own = self.own.map_or(0, |(own, _)| own.steps());
        courses.max().unwrap_or(0).max(own)
    }

    /// `amount` in the step `lead` ahead, from 1, for a run that still runs
    /// then, with room by `margins`; none where nothing says.
    pub(super) fn amount(&self, amount: Amount, lead: usize, margins: Margins) -> Option<InStep> {
        let likely = self.likely(amount, lead);
        let high = self.high(amount, lead, margins.timing);
        let high = high.map(|high| high * margins.size.exp());
        let (likely, high) = (likely.or(high)?, high.or(likely)?);
        Some(InStep {
            likely,
            high: high.max(likely),
        })
    }

    pub(super) fn likely(&self, amount: Amount, lead: usize) -> Option<f64> {
        let mut values: Vec<(f64, f64)> = (self.courses.iter())
            .filter_map(|course| Some((course.likely(amount, lead)?, course.chance)))
            .collect();
        if let Some((usual, chance)) = self.usual(amount, lead) {
            values.push((usual.now, chance));
        }
        quantile(&mut values, LIKELY)
    }

    /// What the run stays within in the step, but for the size margin,
    /// where its phases may come sooner or later by the share `timing` of
    /// the time until then. A course that has ended by then holds nothing,
    /// so a long one alone does not set what is kept for the time after the
    /// others. It is never less than what the run likely holds if it still
    /// runs.
    pub(super) fn high(&self, amount: Amount, lead: usize, timing: f64) -> Option<f64> {
        let mut running: Vec<(f64, f64)> = (self.courses.iter())
            .filter_map(|course| Some((course.most_around(amount, lead, timing)?, course.chance)))
            .collect();
        if let Some((usual, chance)) = self.usual(amount, lead) {
            running.push((usual.now, chance / 2.0));
            running.push((usual.high, chance / 2.0));
        }
        let while_running = quantile(&mut running, LIKELY)?;
        let ended = self
            .courses
            .iter()
            .filter(|course| course.ended_by(lead, timing));
        let ended: f64 = ended.map(|course| course.chance).sum();
        running.push((0.0, ended));
        Some(quantile(&mut running, HIGH)?.max(while_running))
    }

    fn usual(&self, amount: Amount, lead: usize) -> Option<(Usual, f64)> {
        let (own, chance) = self.own?;
        let usual = own.usual(lead, |point| amount.of(point))?;
        let scale = match amount {
            Amount::Memory => self.own_scale.memory,
            Amount::Cpu => self.own_scale.cpu,
        };
        let scaled = Usual {
            now: usual.now * scale,
            high: usual.high * scale,
        };
        Some((scaled, chance))
    }

    /// When each course ends at the speed `at` picks, in steps of `step`.
    pub(super) fn endings(&self, at: impl Fn(&Speed) -> f64, step: Duration) -> Vec<Ending> {
        let ending = |course: &Course<'_>| {
            let left = (course.track.length - course.done as f64).max(0.0);
            let after = left / at(&course.speed) * step.as_secs_f64();
            Ending {
                chance: course.chance,
                after: Duration::try_from_secs_f64(after).unwrap_or(Duration::MAX),
                kind: match course.track.whole {
                    true => EndingKind::Ends,
                    false => EndingKind::LastsPast,
                },
            }
        };
        self.courses.iter().map(ending).collect()
    }
}

impl Course<'_> {
    fn scaled(&self, amount_of: Amount, point: &Point) -> Option<f64> {
        let exponent = match amount_of {
            Amount::Memory => self.scaling.memory,
            Amount::Cpu => self.scaling.cpu,
        };
        let scale = (self.jobs).map_or(1.0, |jobs| amount(exponent, jobs, point.jobs));
        Some(amount_of.of(point)? * scale)
    }

    fn likely(&self, amount: Amount, lead: usize) -> Option<f64> {
        self.scaled(amount, self.track.points.get(self.likely_step(lead))?)
    }

    /// The step it is likely in `lead` steps from now, which may lie past
    /// its end.
    fn likely_step(&self, lead: usize) -> usize {
        self.done + ((lead - 1) as f64 * self.speed.likely).round() as usize
    }

    /// The most of `amount` it reached around the step `lead` ahead; none
    /// where it had ended by all of them.
    fn most_around(&self, amount: Amount, lead: usize, timing: f64) -> Option<f64> {
        let around = self.track.points[self.around(lead, timing)].iter();
        around
            .filter_map(|point| self.scaled(amount, point))
            .reduce(f64::max)
    }

    /// Whether it had ended by all of the steps around the one `lead`
    /// ahead.
    fn ended_by(&self, lead: usize, timing: f64) -> bool {
        self.around(lead, timing).is_empty()
    }

    /// The steps it may be in `lead` steps from now, where its phases may
    /// come sooner or later by the share `timing` of that time.
    fn around(&self, lead: usize, timing: f64) -> Range<usize> {
        let ahead = (lead - 1) as f64;
        let from = (ahead * self.speed.slowest - lead as f64 * timing)
            .max(0.0)
            .round() as usize;
        let to = (ahead * self.speed.likely + lead as f64 * timing).round() as usize;
        let steps = self.track.points.len();
        let from = (self.done + from).min(steps);
        from..(self.done + to + 1).clamp(from, steps)
    }
}
