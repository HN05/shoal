use shoal_protocol::runs::Estimate;

use super::{Activity, JobCost};

/// The memory the machine's work may use in all, below the warning
/// threshold, at which admission counts a job, command or seed build whose
/// estimate passes it. None leaves every build at its estimate.
/// `docs/design/queue.md` gives the reason.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MachineCap(Option<u64>);

impl MachineCap {
    pub fn at(usable: u64) -> Self {
        Self(Some(usable))
    }

    /// What admission counts a build expected to use `memory` at.
    pub fn memory(self, memory: u64) -> u64 {
        self.0.map_or(memory, |usable| memory.min(usable))
    }

    /// Whether admission counts a build expected to use `memory` at less.
    pub fn caps(self, memory: u64) -> bool {
        self.memory(memory) < memory
    }

    /// A build expected to use `expected` bytes, `margin` of them for how
    /// far its predictions miss, as admission counts it: the margin gives
    /// way first, so the central prediction stays as long as that fits.
    pub fn split(self, (expected, margin): (u64, u64)) -> (u64, u64) {
        let capped = self.memory(expected);
        (capped, margin.saturating_sub(expected - capped))
    }

    /// `estimate` as admission counts it.
    pub fn estimate(self, estimate: Estimate) -> Estimate {
        let whole = estimate.margin.map_or(0, |margin| margin.memory);
        let (memory, cut) = self.split((estimate.memory, whole));
        let margin = (estimate.margin).map(|margin| shoal_protocol::runs::Margin {
            memory: cut,
            ..margin
        });
        Estimate {
            memory,
            margin,
            ..estimate
        }
    }

    /// `cost` as admission counts it.
    pub fn cost(self, cost: JobCost) -> JobCost {
        JobCost {
            estimate: cost.estimate.map(|estimate| self.estimate(estimate)),
            ..cost
        }
    }

    /// `activity` as admission counts it: a job, command or seed build at
    /// no more than the machine's work may use, its margin first.
    pub fn activity(self, activity: Activity) -> Activity {
        match activity {
            Activity::Job {
                age,
                cost,
                memory,
                outlasting,
            } => Activity::Job {
                age,
                cost: self.cost(cost),
                memory,
                outlasting,
            },
            Activity::Measured {
                expected: Some(expected),
                margin,
                using,
            } => {
                let (expected, margin) = self.split((expected, margin));
                Activity::Measured {
                    expected: Some(expected),
                    margin,
                    using,
                }
            }
            activity => activity,
        }
    }
}

#[cfg(test)]
mod tests;
