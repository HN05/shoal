//! How busy the machine's CPU and how full its memory were over the last
//! day, in steps of five minutes, which `shoal queue` shows for each
//! machine. `docs/design/queue.md` says why the store keeps them.
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::model::UseStep;
use shoal_store::{Key, State, Write};

use crate::process::load::{CpuTicks, MemoryReading};
use crate::time::UnixTime;

/// How long one step lasts.
pub const STEP: Duration = Duration::from_secs(5 * 60);

/// How long the store keeps a step.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

shoal_store::stored_record! {
    /// One step of the machine's use.
    pub(crate) StepKind(Step) kind machine_use {
        fn key(step: &Step) -> Key {
            step_key(step)
        }
    }
    schema = crate::SCHEMA;
    writer = StepWriter;
    samples = vec![Step {
        at: UnixTime::from_seconds(1_797_818_400),
        cpu_busy_percent: Some(85),
        memory_used_percent: Some(62),
        memory_peak_percent: Some(71),
    }];
}

fn step_key(step: &Step) -> Key {
    Key::new(step.at.seconds().to_string())
}

/// The machine's use over the step that starts `at`: the share of its CPU
/// that ran any work, niced time included, and the mean and highest share
/// of its RAM in use. Each is none where no reading spans the step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    pub at: UnixTime,
    pub cpu_busy_percent: Option<u8>,
    pub memory_used_percent: Option<u8>,
    pub memory_peak_percent: Option<u8>,
}

/// The step that the samples since its start have yet to end.
#[derive(Debug)]
struct Open {
    at: UnixTime,
    last: UnixTime,
    cpu_from: Option<CpuTicks>,
    cpu_to: Option<CpuTicks>,
    memory_sum: f64,
    memory_samples: u32,
    memory_peak: Option<f64>,
}

impl Open {
    fn starting(at: UnixTime, cpu: Option<CpuTicks>) -> Self {
        Self {
            at: step_start(at),
            last: at,
            cpu_from: cpu,
            cpu_to: cpu,
            memory_sum: 0.0,
            memory_samples: 0,
            memory_peak: None,
        }
    }

    fn take(&mut self, at: UnixTime, cpu: Option<CpuTicks>, memory: Option<f64>) {
        self.last = at;
        if cpu.is_some() {
            self.cpu_to = cpu;
        }
        if let Some(memory) = memory {
            self.memory_sum += memory;
            self.memory_samples += 1;
            self.memory_peak = Some(self.memory_peak.map_or(memory, |peak| peak.max(memory)));
        }
    }

    /// The step, with its CPU busy up to `cpu`, where the next starts.
    fn end(&self, cpu: Option<CpuTicks>) -> Step {
        let busy = match (cpu.or(self.cpu_to), self.cpu_from) {
            (Some(to), Some(from)) => to.busy_percent_since(from),
            _ => None,
        };
        let mean =
            (self.memory_samples > 0).then(|| self.memory_sum / f64::from(self.memory_samples));
        Step {
            at: self.at,
            cpu_busy_percent: busy.map(percent),
            memory_used_percent: mean.map(percent),
            memory_peak_percent: self.memory_peak.map(percent),
        }
    }
}

fn percent(share: f64) -> u8 {
    share.round().clamp(0.0, 100.0) as u8
}

/// When the step that holds `at` starts, on the wall clock's five-minute
/// marks.
fn step_start(at: UnixTime) -> UnixTime {
    let step = STEP.as_secs() as i64;
    UnixTime::from_seconds(at.seconds().div_euclid(step) * step)
}

/// The machine's use over the step its samples have yet to end.
#[derive(Debug, Default)]
pub(crate) struct Following {
    open: Option<Open>,
}

impl Following {
    /// Follow the CPU ticks and the memory `reading` taken at `at`, and
    /// return the step this sample ended. A sample more than `gap` after
    /// the previous drops the open step: what ran across the gap is
    /// unknown.
    pub(crate) fn observe(
        &mut self,
        at: UnixTime,
        cpu: Option<CpuTicks>,
        reading: Option<&MemoryReading>,
        gap: Duration,
    ) -> Option<Step> {
        let memory = reading.map(|reading| reading.memory.used_percent());
        if (self.open.as_ref()).is_some_and(|open| at.duration_since(open.last) > gap) {
            self.open = None;
        }
        let ended = match &self.open {
            Some(open) if open.at != step_start(at) => {
                let ended = open.end(cpu);
                self.open = None;
                Some(ended)
            }
            _ => None,
        };
        let open = self.open.get_or_insert_with(|| Open::starting(at, cpu));
        open.take(at, cpu, memory);
        ended
    }
}

/// The steps the store keeps, oldest first.
pub fn steps(state: &State) -> Vec<UseStep> {
    let mut steps: Vec<UseStep> = (state.all::<StepKind>()).map(Step::listed).collect();
    steps.sort_unstable_by_key(|step| step.at);
    steps
}

impl Step {
    fn listed(&self) -> UseStep {
        UseStep {
            at: self.at,
            cpu_busy_percent: self.cpu_busy_percent,
            memory_used_percent: self.memory_used_percent,
            memory_peak_percent: self.memory_peak_percent,
        }
    }
}

/// Keep `step`, and forget the steps older than a day at `now`.
pub(crate) fn record(tx: &Write<'_>, step: Step, now: UnixTime) {
    let writer = StepWriter::new();
    let expired: Vec<Key> = (tx.state().all::<StepKind>())
        .filter(|kept| now.duration_since(kept.at) >= KEPT)
        .map(step_key)
        .collect();
    for key in &expired {
        tx.remove(&writer, key);
    }
    tx.put(&writer, step);
}

#[cfg(test)]
mod tests;
