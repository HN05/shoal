use std::{cmp::Reverse, time::Duration};

use shoal_ids::queue_entry_ids::QueueEntryId;

/// A pause lasts at most this long, and shorter where a key's runs survive
/// pauses only so long. A paused command may hold what the work it gave way
/// to waits for, such as a file lock, so it then stops.
pub const PAUSE_LIMIT: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Margin {
    pub bytes: u64,
    pub lasts: Duration,
}

impl Margin {
    pub const NONE: Self = Self {
        bytes: 0,
        lasts: Duration::ZERO,
    };

    pub fn is_none(self) -> bool {
        self.bytes == 0 || self.lasts.is_zero()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
pub struct Share(f64);

impl Share {
    pub const NONE: Self = Self(0.0);

    pub fn new(value: f64) -> Self {
        match value.is_nan() {
            true => Self::NONE,
            false => Self(value.clamp(0.0, 1.0)),
        }
    }

    pub fn get(self) -> f64 {
        self.0
    }

    fn of(self, duration: Duration) -> Duration {
        duration.mul_f64(self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: QueueEntryId,
    /// How long until it is predicted to end, none while that is unknown
    /// and once it ran past that.
    pub ends_in: Option<Duration>,
    /// How long it has run of its own time, its pauses left out.
    pub active: Duration,
    /// The bytes its stop frees, which its end frees too.
    pub stop_frees: u64,
    /// The bytes its pause frees, none where it cannot pause.
    pub pause_frees: Option<u64>,
    pub pause_limit: Duration,
    /// The share of its work its build tool keeps across a stop.
    pub kept: Share,
}

/// Running work other than the runs that the overrun may pause or stop,
/// which frees `frees` bytes as it ends in `ends_in`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ending {
    pub ends_in: Duration,
    pub frees: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Overrun {
    /// How far, in bytes, memory runs past the plan.
    pub bytes: u64,
    pub margin: Margin,
    /// Whether a build still gives back jobserver tokens beyond what the
    /// plan fits, which frees memory as its jobs end and loses no work.
    pub shedding: bool,
    pub runs: Vec<Run>,
    pub others: Vec<Ending>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    RideOut,
    Pause(QueueEntryId),
    Stop(QueueEntryId),
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Choice {
    response: Response,
    frees: u64,
    loses: Duration,
}

pub fn decide(overrun: &Overrun) -> Response {
    match rides_out(overrun) {
        true => Response::RideOut,
        false => choose(overrun),
    }
}

pub fn choose(overrun: &Overrun) -> Response {
    let choices = (overrun.runs.iter())
        .filter(|run| !spared(overrun, run))
        .flat_map(|run| choices(overrun, run));
    let (enough, short): (Vec<Choice>, Vec<Choice>) =
        choices.partition(|choice| choice.frees >= overrun.bytes);
    let cheapest = (enough.into_iter()).min_by_key(|choice| (choice.loses, Reverse(choice.frees)));
    let largest = || (short.into_iter()).min_by_key(|choice| (Reverse(choice.frees), choice.loses));
    cheapest
        .or_else(largest)
        .map_or(Response::Nothing, |choice| choice.response)
}

fn rides_out(overrun: &Overrun) -> bool {
    if !within_margin(overrun) {
        return false;
    }
    let lasts = overrun.margin.lasts;
    overrun.shedding || freed_within(overrun, None).is_some_and(|within| within <= lasts)
}

fn spared(overrun: &Overrun, run: &Run) -> bool {
    within_margin(overrun) && (run.ends_in).is_some_and(|ends_in| ends_in <= overrun.margin.lasts)
}

fn within_margin(overrun: &Overrun) -> bool {
    !overrun.margin.is_none() && overrun.bytes <= overrun.margin.bytes
}

fn freed_within(overrun: &Overrun, without: Option<&QueueEntryId>) -> Option<Duration> {
    let runs = (overrun.runs.iter())
        .filter(|run| Some(&run.id) != without)
        .filter_map(|run| Some((run.ends_in?, run.stop_frees)));
    let others = (overrun.others.iter()).map(|ending| (ending.ends_in, ending.frees));
    let mut ends: Vec<(Duration, u64)> = runs.chain(others).collect();
    ends.sort_unstable();
    let mut freed = 0u64;
    ends.into_iter().find_map(|(ends_in, frees)| {
        freed = freed.saturating_add(frees);
        (freed >= overrun.bytes).then_some(ends_in)
    })
}

fn choices(overrun: &Overrun, run: &Run) -> Vec<Choice> {
    let stop = Choice {
        response: Response::Stop(run.id.clone()),
        frees: run.stop_frees,
        loses: stop_loses(run),
    };
    let pause = (run.pause_frees.filter(|frees| *frees > 0)).map(|frees| Choice {
        response: Response::Pause(run.id.clone()),
        frees,
        loses: pause_loses(overrun, run),
    });
    std::iter::once(stop).chain(pause).collect()
}

fn stop_loses(run: &Run) -> Duration {
    run.active.saturating_sub(run.kept.of(run.active))
}

fn pause_loses(overrun: &Overrun, run: &Run) -> Duration {
    let limit = run.pause_limit;
    match freed_within(overrun, Some(&run.id)).filter(|wait| *wait < limit) {
        Some(wait) => wait,
        None => limit.saturating_add(stop_loses(run)),
    }
}

#[cfg(test)]
mod tests;
