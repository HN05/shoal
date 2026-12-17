//! What Shoal does when memory runs past what admission planned for: ride
//! the overrun out, pause a run or stop one, whichever loses the least
//! work. `docs/design/protection.md` gives the rule under Overruns.
use std::{cmp::Reverse, time::Duration};

use shoal_ids::queue_entry_ids::QueueEntryId;

/// How long a pause lasts at most. A paused command may hold what the work
/// it gave way to waits for, such as a file lock, so it then stops.
pub const PAUSE_LIMIT: Duration = Duration::from_secs(10 * 60);

/// How far a machine can run over its plan, and for how long, before the
/// overrun hurts its work.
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

/// A share of something whole, from none to all of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
pub struct Share(f64);

impl Share {
    pub const NONE: Self = Self(0.0);

    /// `value` clamped to a share; one that is not a number is none.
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

/// A running command or seed build the overrun may pause or stop.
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
    /// The share of its work its build tool keeps across a stop.
    pub kept: Share,
    /// The risk that it fails after a pause, which loses its work as a stop
    /// that keeps nothing does.
    pub pause_risk: Share,
}

/// Running work other than the runs that the overrun may pause or stop,
/// which frees `frees` bytes as it ends in `ends_in`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ending {
    pub ends_in: Duration,
    pub frees: u64,
}

/// Memory running past what admission planned for, with what may answer it.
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

/// What the overrun calls for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    /// Hold new work and wait: the running work frees enough within the
    /// margin.
    RideOut,
    Pause(QueueEntryId),
    Stop(QueueEntryId),
    /// No run may answer it.
    Nothing,
}

/// One way to answer the overrun, with what it frees and the work it loses.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Choice {
    response: Response,
    frees: u64,
    loses: Duration,
}

/// What `overrun` calls for: riding it out where the running work frees
/// enough within the margin, else what [`choose`] chooses.
pub fn decide(overrun: &Overrun) -> Response {
    match rides_out(overrun) {
        true => Response::RideOut,
        false => choose(overrun),
    }
}

/// The pause or stop that answers `overrun` once it no longer rides out:
/// the one that frees enough and loses least, else the one that frees most.
/// A run predicted to end within the margin's time is neither paused nor
/// stopped.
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

/// Whether the running work frees what `overrun` runs past the plan within
/// its margin's amount and time, or sheds concurrency within it. Without a
/// margin nothing rides out.
fn rides_out(overrun: &Overrun) -> bool {
    if !within_margin(overrun) {
        return false;
    }
    let lasts = overrun.margin.lasts;
    overrun.shedding || freed_within(overrun, None).is_some_and(|within| within <= lasts)
}

/// Whether `run` is predicted to end before `overrun` hurts.
fn spared(overrun: &Overrun, run: &Run) -> bool {
    within_margin(overrun) && (run.ends_in).is_some_and(|ends_in| ends_in <= overrun.margin.lasts)
}

/// Whether `overrun` stays within its margin's amount. Without a margin, or
/// past its amount, the overrun hurts at once.
fn within_margin(overrun: &Overrun) -> bool {
    !overrun.margin.is_none() && overrun.bytes <= overrun.margin.bytes
}

/// How long until the running work, but the run `without`, frees what
/// `overrun` runs past the plan by ending, none where its predicted ends
/// never do.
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

/// The work a pause of `run` loses: the time it waits until the others
/// free room for it again, plus what it ran, weighted by the risk that it
/// fails after the pause. One that would wait past the pause limit stops
/// there, losing that wait and its stop.
fn pause_loses(overrun: &Overrun, run: &Run) -> Duration {
    match freed_within(overrun, Some(&run.id)).filter(|wait| *wait < PAUSE_LIMIT) {
        Some(wait) => wait.saturating_add(run.pause_risk.of(run.active)),
        None => PAUSE_LIMIT.saturating_add(stop_loses(run)),
    }
}

#[cfg(test)]
mod tests;
