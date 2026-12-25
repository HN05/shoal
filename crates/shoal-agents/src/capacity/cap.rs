use shoal_protocol::runs::Estimate;

use super::{Activity, JobCost};

/// `None` leaves every build at its estimate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MachineCap(Option<u64>);

impl MachineCap {
    pub fn at(usable: u64) -> Self {
        Self(Some(usable))
    }

    pub fn memory(self, memory: u64) -> u64 {
        self.0.map_or(memory, |usable| memory.min(usable))
    }

    pub fn caps(self, memory: u64) -> bool {
        self.memory(memory) < memory
    }

    /// The margin gives way first, so the central prediction stays as long as
    /// that fits.
    pub fn split(self, (expected, margin): (u64, u64)) -> (u64, u64) {
        let capped = self.memory(expected);
        (capped, margin.saturating_sub(expected - capped))
    }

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

    pub fn cost(self, cost: JobCost) -> JobCost {
        JobCost {
            estimate: cost.estimate.map(|estimate| self.estimate(estimate)),
            ..cost
        }
    }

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
