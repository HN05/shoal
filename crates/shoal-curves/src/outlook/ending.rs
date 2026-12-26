//! When a run ends.
use std::time::Duration;

use super::{HIGH, LIKELY};

/// How much longer a run is active. Pauses don't count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct End {
    /// The run ends by then with a chance of one half; none where the
    /// evidence stops short of saying.
    pub likely: Option<Duration>,
    /// The run ends by then with a chance of [`HIGH`]; none
    /// where the evidence stops short of saying, as where the runs that got
    /// this far were interrupted.
    pub late: Option<Duration>,
}

/// What one possible course of a run says of its end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Ending {
    pub(super) chance: f64,
    /// In steps from now.
    pub(super) after: f64,
    pub(super) kind: EndingKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EndingKind {
    Ends,
    /// It lasts at least that long: the run it resembles was cut short.
    LastsPast,
}

/// The steps by which a run has ended with a chance of `share`, by the
/// product-limit estimate over `endings`, which counts a run cut short only
/// until it was; none where the chance never gets there, as while a chance
/// of `unknown` says nothing of an end.
pub(super) fn ended_by(endings: &[Ending], unknown: f64, share: f64) -> Option<f64> {
    let mut endings = endings.to_vec();
    // An interruption at an end's own time still counts for that end.
    endings.sort_unstable_by(|one, other| {
        (one.after.total_cmp(&other.after)).then((one.kind as u8).cmp(&(other.kind as u8)))
    });
    let mut left = endings.iter().map(|ending| ending.chance).sum::<f64>() + unknown;
    let mut lasting = 1.0;
    for ending in endings {
        if ending.kind == EndingKind::Ends && left > 0.0 {
            lasting *= (1.0 - ending.chance / left).max(0.0);
            if lasting <= 1.0 - share + 1e-9 {
                return Some(ending.after);
            }
        }
        left -= ending.chance;
    }
    None
}

impl End {
    /// The end `likely` and `late` give for each share, in steps of `step`.
    pub(super) fn of(by: impl Fn(f64) -> Option<f64>, late: f64, step: Duration) -> Self {
        let lasting =
            |steps: f64| Duration::try_from_secs_f64(steps.max(0.0) * step.as_secs_f64()).ok();
        Self {
            likely: by(LIKELY).and_then(lasting),
            late: by(HIGH).and_then(|steps| lasting(steps * late)),
        }
    }
}
