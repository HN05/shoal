//! What a run that ended teaches later forecasts: which earlier runs it
//! turned out to resemble, and what room a forecast of it needed. Both are
//! read from forecasts made from the runs before it alone.
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    Follower, LEFT_OUT, Relation,
    ahead::{Ahead, Amount, Possible},
    margins::{Check, Losses, Margins, TIMING},
    matching::Matching,
    own::Own,
    track::{Point, points},
};
use crate::curve::Curve;

/// About how many times over a run, and how many steps ahead each time, a
/// lesson checks its forecast.
const CHECKS: usize = 12;

/// What one run teaches.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Lesson {
    /// How far it resembled the earlier runs of each [`Relation`], in that
    /// order, none for one without a run to resemble.
    resembled: [Option<f32>; 3],
    /// None where it was too short to check a forecast of it.
    losses: Option<Losses>,
}

/// What the runs before a run taught.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Learned {
    margins: Margins,
    /// By [`Relation`].
    resembled: [Share; 3],
}

/// How often a run resembled the earlier ones of a relation.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Share {
    resembled: f64,
    of: f64,
}

/// What each relation counts for before any run taught it, closer runs
/// first, as so many runs that resembled one of it of [`UNTAUGHT_RUNS`].
const UNTAUGHT: [f64; 3] = [4.0, 2.0, 1.0];
const UNTAUGHT_RUNS: f64 = 5.0;

impl Default for Learned {
    fn default() -> Self {
        Self::from_lessons([])
    }
}

impl Learned {
    pub fn from_lessons<'a>(lessons: impl IntoIterator<Item = &'a Lesson>) -> Self {
        let lessons: Vec<&Lesson> = lessons.into_iter().collect();
        let share = |relation: usize| {
            let taught = lessons
                .iter()
                .filter_map(|lesson| lesson.resembled[relation]);
            taught.fold(
                Share {
                    resembled: UNTAUGHT[relation],
                    of: UNTAUGHT_RUNS,
                },
                |share, resembled| Share {
                    resembled: share.resembled + f64::from(resembled),
                    of: share.of + 1.0,
                },
            )
        };
        Self {
            margins: Margins::learned(lessons.iter().filter_map(|lesson| lesson.losses.as_ref())),
            resembled: [share(0), share(1), share(2)],
        }
    }

    pub(super) fn margins(&self) -> Margins {
        self.margins
    }

    /// The chance that a run resembles each earlier run, given how each
    /// relates to it. The runs of a relation share its chance.
    pub(super) fn priors(&self, relations: &[Relation]) -> Vec<f64> {
        let count = |wanted: usize| {
            let related = relations
                .iter()
                .filter(|relation| **relation as usize == wanted);
            related.count() as f64
        };
        let counts = [count(0), count(1), count(2)];
        let shares: Vec<f64> = (self.resembled.iter().zip(counts))
            .map(|(share, count)| {
                if count > 0.0 {
                    share.resembled / share.of
                } else {
                    0.0
                }
            })
            .collect();
        // A relation alone leaves the rest of its chance to resembling
        // none, and several share what the closest one alone would leave.
        let resembles = shares.iter().copied().fold(0.0, f64::max);
        let sum: f64 = shares.iter().sum();
        let of = |relation: &Relation| {
            let at = *relation as usize;
            resembles * shares[at] / sum / counts[at]
        };
        relations.iter().map(of).collect()
    }
}

impl Follower {
    /// What the run teaches once it ended with `curve`, `paused` of its
    /// time spent paused; none without an earlier run or a second step.
    pub fn lesson(&self, curve: &Curve, paused: Duration) -> Option<Lesson> {
        let points = points(curve, paused, self.step, &self.names);
        if self.tracks.is_empty() || points.len() < 2 {
            return None;
        }
        let mut matching = Matching::new(&self.tracks, &self.priors);
        let mut resembled = vec![0.0; self.tracks.len()];
        let mut checks = Vec::new();
        let every = points.len().div_ceil(CHECKS);
        for (at, point) in points.iter().enumerate() {
            matching.follow(&self.tracks, &self.priors, point);
            for (run, share) in resembled.iter_mut().enumerate() {
                *share += matching.resembles(run) / points.len() as f64;
            }
            if at % every == 0 {
                let (so_far, ahead) = points.split_at(at + 1);
                checks.extend(self.checks(&matching, so_far, ahead));
            }
        }
        let of = |wanted: Relation| {
            let related = || {
                self.relations
                    .iter()
                    .zip(&resembled)
                    .filter(|(relation, _)| **relation == wanted)
            };
            (related().next().is_some()).then(|| related().map(|(_, share)| *share as f32).sum())
        };
        Some(Lesson {
            resembled: [Relation::Same, Relation::Similar, Relation::Repository].map(of),
            losses: Losses::of(&checks),
        })
    }

    /// The forecast `matching` makes after the steps `so_far` against what
    /// the run reached in some of the steps `ahead`.
    fn checks(&self, matching: &Matching, so_far: &[Point], ahead: &[Point]) -> Vec<Check> {
        let own = Own::latest(so_far);
        let places = matching.places(LEFT_OUT);
        let forecast = Ahead::at(
            &Possible {
                tracks: &self.tracks,
                places: &places,
                started: true,
                own: Some((&own, matching.unlike())),
                scaling: self.scaling,
            },
            own.jobs(),
        );
        let checked = (1..)
            .zip(ahead)
            .step_by(ahead.len().div_ceil(CHECKS).max(1));
        let read = checked.filter(|(_, point)| point.read);
        let checks: Vec<Check> = read
            .filter_map(|(lead, point)| {
                let mut room = [0.0; TIMING.len()];
                for (room, timing) in room.iter_mut().zip(TIMING) {
                    *room = forecast.high(Amount::Memory, lead, timing)?;
                }
                Some(Check::new(room, point.memory))
            })
            .collect();
        let share = 1.0 / checks.len() as f64;
        checks
            .into_iter()
            .map(|check| check.weighed(share))
            .collect()
    }
}
