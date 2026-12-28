//! What runs hold and use at other jobs than they ran at.
use super::track::Track;

/// How an amount grows with a run's jobs, as the power of their ratio: 0
/// where it stays the same, 1 where it grows with them. None while the
/// earlier runs all ran at the same jobs.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Scaling {
    pub(super) memory: Option<f64>,
    pub(super) cpu: Option<f64>,
}

impl Scaling {
    /// The median over each two of `tracks` that ran at different jobs.
    pub(super) fn of(tracks: &[Track]) -> Self {
        let memory = |track: &Track| {
            let peak = track.points.iter().map(|point| point.memory).max()?;
            Some(peak as f64)
        };
        let cpu = |track: &Track| {
            let read = track.points.iter().filter_map(|point| point.millicores);
            let (sum, count) = read.fold((0.0, 0.0), |(sum, count), millicores| {
                (sum + f64::from(millicores), count + 1.0)
            });
            (count > 0.0).then(|| sum / count)
        };
        Self {
            memory: exponent(tracks, memory),
            cpu: exponent(tracks, cpu),
        }
    }
}

fn exponent(tracks: &[Track], amount: impl Fn(&Track) -> Option<f64>) -> Option<f64> {
    let runs: Vec<(f64, f64)> = (tracks.iter())
        .filter(|track| track.whole)
        .filter_map(|track| Some((f64::from(jobs(track)?.max(1)), amount(track)?)))
        .filter(|(_, amount)| *amount > 0.0)
        .collect();
    let mut exponents: Vec<f64> = (runs.iter().enumerate())
        .flat_map(|(at, one)| runs[at + 1..].iter().map(move |other| (one, other)))
        .filter(|((one, _), (other, _))| one != other)
        .map(|((one, of_one), (other, of_other))| (of_other / of_one).ln() / (other / one).ln())
        .collect();
    exponents.sort_unstable_by(f64::total_cmp);
    let median = exponents.get(exponents.len() / 2)?;
    Some(median.clamp(0.0, 1.0))
}

/// The jobs a run ran at in half its steps or more.
fn jobs(track: &Track) -> Option<u32> {
    let mut jobs: Vec<u32> = track.points.iter().filter_map(|point| point.jobs).collect();
    jobs.sort_unstable();
    jobs.get(jobs.len() / 2).copied()
}

/// How much more a run at `jobs` holds or uses than one at `ran`, by
/// `exponent`. Where nothing says, more jobs count in full and fewer save
/// nothing, so an amount is never less than the evidence allows.
pub(super) fn amount(exponent: Option<f64>, jobs: u32, ran: Option<u32>) -> f64 {
    let Some(ratio) = ratio(jobs, ran) else {
        return 1.0;
    };
    match exponent {
        Some(exponent) => ratio.powf(exponent),
        None => ratio.max(1.0),
    }
}

/// How many steps of an earlier run a run passes in one of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Speed {
    pub(super) slowest: f64,
    pub(super) likely: f64,
    pub(super) fastest: f64,
}

impl Speed {
    /// The speed of the earlier run itself.
    pub(super) const SAME: Self = Self::known(1.0);

    const fn known(speed: f64) -> Self {
        Self {
            slowest: speed,
            likely: speed,
            fastest: speed,
        }
    }

    /// The speed of a run at `jobs` beside one at `ran`, by the `exponent`
    /// its CPU grows with. Where nothing says, more jobs likely save no
    /// time and fewer likely cost none, but either may count in full.
    pub(super) fn at(exponent: Option<f64>, jobs: u32, ran: Option<u32>) -> Self {
        let Some(ratio) = ratio(jobs, ran) else {
            return Self::SAME;
        };
        match exponent {
            Some(exponent) => Self::known(ratio.powf(exponent)),
            None => Self {
                slowest: ratio.min(1.0),
                likely: 1.0,
                fastest: ratio.max(1.0),
            },
        }
    }
}

fn ratio(jobs: u32, ran: Option<u32>) -> Option<f64> {
    Some(f64::from(jobs.max(1)) / f64::from(ran?.max(1)))
}
