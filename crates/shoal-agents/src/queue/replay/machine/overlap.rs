use std::collections::HashMap;
use std::time::Duration;

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_schedule::overlap::{self, Flows, Observer, Run, Runs, Sample, Seen, Spent};
use shoal_schedule::pressure::Flow;
use tokio::time::Instant;

use super::{Machine, State};
use crate::overload::overruns::{OverlapSeen, OverrunRecord};

/// What the simulated kernel counts, by which the daemon's own judgement
/// tells whether the runs gain from sharing memory through swap.
#[derive(Debug, Default)]
pub(super) struct Overlapping {
    observer: Observer,
    counts: Flow,
    /// The CPU time each command and seed build spent.
    spent: HashMap<QueueEntryId, Duration>,
    past_ram: u64,
    seen: Option<Seen>,
    /// Whether each of the latest measured overlaps hurt.
    hurt: Vec<bool>,
}

impl Overlapping {
    pub(super) fn may_plan(&self) -> bool {
        overlap::may_plan(self.seen, &self.hurt)
    }

    pub(super) fn ended(&mut self, overrun: &OverrunRecord) {
        let Some(overlap) = overrun.overlap else {
            return;
        };
        self.hurt.push(overlap == OverlapSeen::Hurt);
        let surplus = self.hurt.len().saturating_sub(overlap::KEPT);
        self.hurt.drain(..surplus);
    }
}

impl Machine {
    /// Judge at `at` what the runs did over the steps before.
    pub(super) fn judge_overlap(&mut self, at: Instant) -> Option<Seen> {
        let at = at.into_std();
        let runs: Runs = (self.work.iter())
            .filter(|work| work.measured() && matches!(work.state, State::Running { .. }))
            .map(|work| {
                let id = &work.arrival.id;
                let user = self.overlapping.spent.get(id).copied().unwrap_or_default();
                let spent = Spent {
                    at,
                    user,
                    total: user,
                };
                let run = Run {
                    spent: Some(spent),
                    expected: None,
                };
                (id.clone(), run)
            })
            .collect();
        let sample = Sample {
            at,
            runs,
            cores: self.cores.capacity() as f64 / 1000.0,
            flows: Some(Flows {
                host: self.overlapping.counts,
                work: None,
            }),
            short: Some(self.overlapping.past_ram > 0),
        };
        self.overlapping.seen = self.overlapping.observer.observe(sample);
        self.overlapping.seen
    }

    /// Count over `step` the CPU time of the runs, each of which demands its
    /// entry in `demands` and gets `pace` of it, and the pages that moved.
    pub(super) fn count_overlap(&mut self, step: Duration, demands: &[u64], pace: f64) {
        for (work, demand) in self.work.iter().zip(demands) {
            let used = step.mul_f64(*demand as f64 / 1000.0 * pace);
            *(self.overlapping.spent)
                .entry(work.arrival.id.clone())
                .or_default() += used;
        }
        let Some(swap) = self.memory.swap else {
            return;
        };
        let past_ram = self.past_ram(swap);
        let left = past_ram.saturating_sub(self.overlapping.past_ram);
        self.overlapping.past_ram = past_ram;
        // What the runs use past RAM comes back each step, in place of as
        // much that leaves.
        let returned = swap.used_of(self.in_use()).saturating_sub(swap.ram);
        let evicted = left.saturating_add(returned);
        let counts = &mut self.overlapping.counts;
        counts.evictions += u64::from(evicted > 0);
        counts.reclaimed += evicted;
        counts.reclaimed_in_all += evicted;
        counts.returned += returned;
    }
}
