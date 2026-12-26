//! Keeps what this machine's pauses and stops freed, for whoever plans on
//! memory that another one is to free. `docs/design/protection.md` gives the
//! rule under What an action frees.
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use shoal_schedule::{
    pressure::{Assessment, Shortage},
    relief::{Action, Relief, Reliefs, Wanted},
};

use crate::Agents;

#[derive(Debug, Default)]
pub(crate) struct Measured(Mutex<Reliefs>);

/// An action under way, with what its measurement needs from its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Acting {
    at: Instant,
    action: Action,
    short: bool,
}

/// What came of an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Outcome {
    /// The bytes the work held in RAM.
    pub held: u64,
    pub freed: u64,
    pub took: Duration,
    /// Whether the action ran its course.
    pub finished: bool,
}

impl Agents {
    /// Begin to measure `action`. None while nothing tells whether memory is
    /// short, which decides what the measurement says.
    pub(crate) fn acting(&self, action: Action) -> Option<Acting> {
        let config = self.config.current();
        let judged = self.memory_judged(&config.machine.overload)?;
        Some(Acting {
            at: Instant::now(),
            action,
            short: is_short(&judged)?,
        })
    }

    /// Keep what came of `acting`.
    pub(crate) fn acted(&self, acting: Acting, outcome: Outcome) {
        let Outcome {
            held,
            freed,
            took,
            finished,
        } = outcome;
        let relief = Relief {
            at: Instant::now(),
            action: acting.action,
            short: acting.short,
            held,
            freed,
            took,
            finished,
        };
        (self.reliefs.0.lock().expect("reliefs do not panic")).count(relief);
    }

    /// The bytes that `action` on work holding `held` bytes in RAM is sure to
    /// free within `within`. None where this machine measured too little: then
    /// nobody may plan on any, but an emergency stop goes ahead by what the
    /// work holds.
    pub fn frees_within(&self, action: Action, held: u64, within: Duration) -> Option<u64> {
        let short = self.acting(action)?.short;
        let wanted = Wanted {
            action,
            short,
            held,
            within,
        };
        let reliefs = self.reliefs.0.lock().expect("reliefs do not panic");
        reliefs.frees_within(wanted, Instant::now())
    }
}

impl Acting {
    /// How long ago it began.
    pub(crate) fn elapsed(&self) -> Duration {
        self.at.elapsed()
    }
}

/// None while a missing reading leaves it open.
fn is_short(judged: &Assessment) -> Option<bool> {
    let sides = [Some(judged.host), judged.work];
    let any = |is: fn(&Shortage) -> bool| sides.iter().flatten().any(is);
    match any(|side| matches!(side, Shortage::Short(_))) {
        true => Some(true),
        false => (!any(|side| matches!(side, Shortage::Unknown(_)))).then_some(false),
    }
}

#[cfg(test)]
mod tests;
