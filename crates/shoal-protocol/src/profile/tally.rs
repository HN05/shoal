//! A unit of work's tally: its time per kind of step and its slowest steps,
//! kept in a fixed size so that adding a step allocates nothing.
use std::{panic::Location, time::Duration};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How many of its slowest steps a tally keeps.
pub const SLOWEST: usize = 5;

/// What a step of a unit spent its time on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Waiting for the store's thread to take an operation.
    StoreQueue,
    /// The store's thread running an operation.
    StoreRun,
    /// Waiting for a gate.
    GateWait,
    /// Holding a gate, which overlaps the steps taken meanwhile.
    GateHold,
    /// A subprocess run.
    Subprocess,
    /// A call on the hub link, until its reply.
    HubCall,
}

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::StoreQueue,
        Self::StoreRun,
        Self::GateWait,
        Self::GateHold,
        Self::Subprocess,
        Self::HubCall,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::StoreQueue => "store_queue",
            Self::StoreRun => "store_run",
            Self::GateWait => "gate_wait",
            Self::GateHold => "gate_hold",
            Self::Subprocess => "subprocess",
            Self::HubCall => "hub_call",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::StoreQueue => 0,
            Self::StoreRun => 1,
            Self::GateWait => 2,
            Self::GateHold => 3,
            Self::Subprocess => 4,
            Self::HubCall => 5,
        }
    }

    /// Whether its time is the unit's own work rather than time that
    /// overlaps other steps, as holding a gate does.
    fn is_own_work(self) -> bool {
        match self {
            Self::StoreQueue
            | Self::StoreRun
            | Self::GateWait
            | Self::Subprocess
            | Self::HubCall => true,
            Self::GateHold => false,
        }
    }
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a step timed: the source line of a store operation, a gate's name,
/// or a command or call. Text is copied only for a step a tally keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Line(&'static Location<'static>),
    Named(&'static str),
    Text(String),
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Line(location) => write!(f, "{}:{}", location.file(), location.line()),
            Self::Named(name) => f.write_str(name),
            Self::Text(text) => f.write_str(text),
        }
    }
}

/// One timed step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub kind: Kind,
    pub source: Source,
    pub elapsed: Duration,
}

/// A unit's time per kind of step and its slowest steps.
#[derive(Debug, Default, Clone)]
pub struct Tally {
    totals: [Duration; Kind::ALL.len()],
    slowest: [Option<Step>; SLOWEST],
}

impl Tally {
    /// Count a step of `kind` that took `elapsed`, keeping it among the
    /// slowest when it is one of them. `source` runs only then.
    pub fn add(&mut self, kind: Kind, elapsed: Duration, source: impl FnOnce() -> Source) {
        self.totals[kind.index()] += elapsed;
        let Some(slot) = self.replaced_by(elapsed) else {
            return;
        };
        *slot = Some(Step {
            kind,
            source: source(),
            elapsed,
        });
    }

    /// The slot a step that took `elapsed` takes: an empty one, else that of
    /// the fastest kept step when this one is slower.
    fn replaced_by(&mut self, elapsed: Duration) -> Option<&mut Option<Step>> {
        let fastest =
            (self.slowest.iter_mut()).min_by_key(|kept| kept.as_ref().map(|step| step.elapsed))?;
        match fastest {
            Some(step) if step.elapsed >= elapsed => None,
            _ => Some(fastest),
        }
    }

    /// The time its steps of `kind` took together.
    pub fn total(&self, kind: Kind) -> Duration {
        self.totals[kind.index()]
    }

    /// The time of the steps that are its own work, leaving out what
    /// overlaps them, such as holding a gate.
    pub fn own_work(&self) -> Duration {
        (Kind::ALL.into_iter())
            .filter(|kind| kind.is_own_work())
            .map(|kind| self.total(kind))
            .sum()
    }

    /// Its slowest steps, the slowest first.
    pub fn slowest(&self) -> Vec<&Step> {
        let mut steps: Vec<&Step> = self.slowest.iter().flatten().collect();
        steps.sort_by_key(|step| std::cmp::Reverse(step.elapsed));
        steps
    }
}

#[cfg(test)]
mod tests;
