//! What this machine's own actions freed of memory, and how fast. Only what it
//! measured lately predicts the next one: what a pause frees depends on its
//! swap and on whether memory was short.

use std::{collections::VecDeque, time::Duration};

use shoal_protocol::time::UnixTime;

/// How many measurements of one kind the prediction reads, the latest first.
/// Those cut short are a kind of their own, so they push out none that ran
/// their course.
const KEPT: usize = 8;

/// How many of actions that ran their course it needs before anyone may plan
/// on it: only those tell how much of the memory goes.
const ENOUGH: usize = 3;

/// How long a measurement stands. Stops for memory pressure come days apart,
/// and a machine's swap changes more rarely still.
pub const STANDS_FOR: Duration = Duration::from_secs(7 * 24 * 3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Freezes the work and moves its memory to swap.
    Pause,
    Stop,
    /// Lowers the work's cap, so the kernel reclaims from it as it runs.
    Throttle,
}

/// What one action came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Relief {
    pub at: UnixTime,
    pub action: Action,
    /// Whether memory was short as it began. macOS frees little of a paused
    /// process before then.
    pub short: bool,
    /// The bytes the work held in RAM as it began.
    pub held: u64,
    pub freed: u64,
    /// How long until that showed.
    pub took: Duration,
    /// Whether the action ran its course. One cut short, as by a stop, freed
    /// no more only for want of time.
    pub finished: bool,
}

impl Relief {
    /// What it would have freed of `held` bytes within `within`: its share of
    /// them, at no more than its rate. One cut short tells its rate alone:
    /// without it, only actions fast enough to finish would predict. A stop frees at once as its processes
    /// exit, however much they hold, so it frees nothing before then.
    fn frees(&self, held: u64, within: Duration) -> u64 {
        let share = match self.finished {
            true => scaled(held, self.freed.min(self.held), self.held),
            false => held,
        };
        match self.action {
            Action::Stop if within < self.took => 0,
            Action::Stop => share,
            Action::Pause | Action::Throttle => share.min(self.moved(within)),
        }
    }

    /// The bytes that its rate moves within `within`.
    fn moved(&self, within: Duration) -> u64 {
        match self.took.is_zero() {
            true => u64::MAX,
            false => scaled(self.freed, nanos(within), nanos(self.took)),
        }
    }
}

/// The least and the most that the measurements predict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spread {
    pub least: u64,
    pub most: u64,
}

/// The latest measurements of each action, with and without memory short.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reliefs(VecDeque<Relief>);

impl Reliefs {
    /// Keep `relief` in place of the oldest of its kind. Work that held nothing
    /// measures nothing, nor does an action cut short at once.
    pub fn count(&mut self, relief: Relief) {
        if relief.held == 0 || (!relief.finished && relief.took.is_zero()) {
            return;
        }
        let kind = |relief: &Relief| (relief.action, relief.short, relief.finished);
        let like = |kept: &Relief| kind(kept) == kind(&relief);
        if self.0.iter().filter(|kept| like(kept)).count() >= KEPT {
            let oldest = self.0.iter().position(like);
            oldest.map(|index| self.0.remove(index));
        }
        self.0.push_back(relief);
    }

    /// The bytes that `action` is sure to free of `held` within `within`: the
    /// least of what was measured. None while too little was: then nobody may
    /// plan on any, but an emergency stop goes ahead by what the work holds.
    pub fn frees_within(&self, wanted: Wanted, now: UnixTime) -> Option<u64> {
        self.spread(wanted, now).map(|spread| spread.least)
    }

    /// The oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &Relief> {
        self.0.iter()
    }

    pub fn spread(&self, wanted: Wanted, now: UnixTime) -> Option<Spread> {
        let (finished, cut): (Vec<&Relief>, Vec<&Relief>) = (self.0.iter())
            .filter(|kept| (kept.action, kept.short) == (wanted.action, wanted.short))
            .filter(|kept| now.duration_since(kept.at) < STANDS_FOR)
            .partition(|kept| kept.finished);
        if finished.len() < ENOUGH {
            return None;
        }
        let frees = |kept: &&Relief| kept.frees(wanted.held, wanted.within);
        Some(Spread {
            least: finished.iter().chain(&cut).map(frees).min()?,
            most: finished.iter().map(frees).max()?,
        })
    }
}

/// Those measured before, the oldest first.
impl FromIterator<Relief> for Reliefs {
    fn from_iter<I: IntoIterator<Item = Relief>>(measured: I) -> Self {
        let mut reliefs = Self::default();
        measured
            .into_iter()
            .for_each(|relief| reliefs.count(relief));
        reliefs
    }
}

/// What an action is asked to free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    pub action: Action,
    /// Whether memory is short now.
    pub short: bool,
    /// The bytes the work holds in RAM.
    pub held: u64,
    pub within: Duration,
}

/// `bytes` times `part` over `whole`, which is not zero.
fn scaled(bytes: u64, part: u64, whole: u64) -> u64 {
    let scaled = u128::from(bytes) * u128::from(part) / u128::from(whole);
    u64::try_from(scaled).unwrap_or(u64::MAX)
}

fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
