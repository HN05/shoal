use std::time::{Duration, Instant};

use shoal_protocol::time::UnixTime;
use shoal_schedule::relief::{Action, Relief, Wanted};

use crate::{Agents, memory_pressure::is_short};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Acting {
    at: Instant,
    action: Action,
    short: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub held: u64,
    pub freed: u64,
    pub took: Duration,
    pub finished: bool,
}

impl Agents {
    pub(crate) fn acting(&self, action: Action) -> Option<Acting> {
        let config = self.config.current();
        let judged = self.memory_judged(&config.machine.overload)?;
        Some(Acting {
            at: Instant::now(),
            action,
            short: is_short(&judged)?,
        })
    }

    pub(crate) async fn acted(&self, acting: Acting, outcome: Outcome) {
        let Outcome {
            held,
            freed,
            took,
            finished,
        } = outcome;
        let relief = Relief {
            at: UnixTime::now(),
            action: acting.action,
            short: acting.short,
            held,
            freed,
            took,
            finished,
        };
        self.keep_measured(move |measured| measured.reliefs.count(relief))
            .await;
    }

    /// `None` where this machine measured too little: then nobody may plan on any,
    /// but an emergency stop goes ahead by what the work holds.
    pub fn frees_within(&self, action: Action, held: u64, within: Duration) -> Option<u64> {
        let short = self.acting(action)?.short;
        let wanted = Wanted {
            action,
            short,
            held,
            within,
        };
        (self.measured()?.reliefs).frees_within(wanted, UnixTime::now())
    }
}

impl Acting {
    pub(crate) fn elapsed(&self) -> Duration {
        self.at.elapsed()
    }
}

#[cfg(test)]
mod tests;
