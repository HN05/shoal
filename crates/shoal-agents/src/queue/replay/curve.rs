use std::time::Duration;

use shoal_curves::{Curve, FifoUse};
use shoal_schedule::feedback::growth::Held;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCurve {
    step: Duration,
    /// A step nothing read holds what the step before it held, and the steps
    /// before the first reading hold that reading.
    memory: Vec<u64>,
    cpu: Option<CpuSteps>,
    jobs: Vec<u32>,
}

/// A step nothing read takes the mean of those read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CpuSteps {
    millicores: Vec<u32>,
    mean: u32,
}

impl RunCurve {
    pub fn of(curve: &Curve) -> Option<Self> {
        if curve.step().is_zero() {
            return None;
        }
        let steps = curve.steps();
        let first = steps.iter().flatten().next()?.memory;
        let memory = (steps.iter())
            .scan(first, |held, step| {
                *held = step.as_ref().map_or(*held, |step| step.memory);
                Some(*held)
            })
            .collect();
        let millicores = steps.iter().map(|step| step.as_ref()?.millicores);
        Some(Self {
            step: curve.step(),
            memory,
            cpu: CpuSteps::of(millicores.collect()),
            jobs: match curve.fifo_use() {
                FifoUse::Read => (steps.iter())
                    .map(|step| step.as_ref().and_then(|step| step.concurrency).unwrap_or(1))
                    .collect(),
                FifoUse::Ignored | FifoUse::Unknown => Vec::new(),
            },
        })
    }

    pub(super) fn held(&self) -> Held<'_> {
        Held {
            step: self.step,
            memory: &self.memory,
        }
    }

    pub(super) fn ramped(&self, step: Duration) -> Self {
        let parts = (self.step.as_millis() / step.as_millis().max(1)) as usize;
        if parts < 2 {
            return self.clone();
        }
        let parts = parts as u64;
        let before = std::iter::once(self.memory.first()).chain(self.memory.iter().map(Some));
        let memory = (before.flatten().zip(&self.memory))
            .flat_map(|(&from, &to)| {
                (1..=parts).map(move |part| match to > from {
                    true => from + (to - from) / parts * part,
                    false => to,
                })
            })
            .collect();
        fn repeated(values: &[u32], parts: u64) -> Vec<u32> {
            (values.iter())
                .flat_map(|value| (0..parts).map(move |_| *value))
                .collect()
        }
        Self {
            step: self.step / parts as u32,
            memory,
            cpu: self.cpu.as_ref().map(|cpu| CpuSteps {
                millicores: repeated(&cpu.millicores, parts),
                mean: cpu.mean,
            }),
            jobs: repeated(&self.jobs, parts),
        }
    }

    pub fn jobs_at(&self, progress: Duration) -> u32 {
        self.index(progress, &self.jobs).unwrap_or(1).max(1)
    }

    /// It holds that whatever jobs it runs.
    pub fn least_until(&self, progress: Duration) -> Option<u64> {
        let steps = self.steps_until(progress).min(self.memory.len());
        self.memory[..steps].iter().copied().min()
    }

    #[cfg(test)]
    pub(crate) fn steady(millicores: u32) -> Self {
        Self {
            step: Duration::from_secs(1),
            memory: Vec::new(),
            cpu: Some(CpuSteps {
                millicores: Vec::new(),
                mean: millicores,
            }),
            jobs: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn using(self, millicores: Vec<u32>) -> Self {
        Self {
            cpu: CpuSteps::of(millicores.into_iter().map(Some).collect()),
            ..self
        }
    }

    #[cfg(test)]
    pub(crate) fn of_steps(step: Duration, millicores: Vec<u32>) -> Self {
        Self {
            step,
            memory: Vec::new(),
            cpu: CpuSteps::of(millicores.into_iter().map(Some).collect()),
            jobs: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn of_memory(step: Duration, memory: Vec<u64>) -> Self {
        Self {
            step,
            memory,
            cpu: None,
            jobs: Vec::new(),
        }
    }

    /// A shorter run skips the curve's start, and a longer one begins with its
    /// first step for the time it adds.
    pub(super) fn ending_alike(&self, recorded: Duration, runs_for: Duration) -> Self {
        let steps = |difference: Duration| {
            let steps = difference.as_millis() / self.step.as_millis();
            usize::try_from(steps).unwrap_or(usize::MAX)
        };
        let change = match runs_for < recorded {
            true => Lengthen::Skip(steps(recorded - runs_for)),
            false => Lengthen::Repeat(steps(runs_for - recorded)),
        };
        Self {
            step: self.step,
            memory: change.of(&self.memory),
            cpu: (self.cpu.as_ref()).map(|cpu| CpuSteps {
                millicores: change.of(&cpu.millicores),
                mean: cpu.mean,
            }),
            jobs: change.of(&self.jobs),
        }
    }

    pub fn cpu_at(&self, progress: Duration) -> Option<u32> {
        let cpu = self.cpu.as_ref()?;
        Some(self.index(progress, &cpu.millicores).unwrap_or(cpu.mean))
    }

    pub fn mean_cpu(&self) -> Option<u32> {
        self.cpu.as_ref().map(|cpu| cpu.mean)
    }

    pub fn memory_at(&self, progress: Duration) -> Option<u64> {
        (self.index(progress, &self.memory)).or_else(|| self.memory.last().copied())
    }

    pub fn most_until(&self, progress: Duration) -> Option<u64> {
        let steps = self.steps_until(progress).min(self.memory.len());
        self.memory[..steps].iter().copied().max()
    }

    fn index<T: Copy>(&self, progress: Duration, values: &[T]) -> Option<T> {
        let index = progress.as_millis() / self.step.as_millis();
        (usize::try_from(index).ok()).and_then(|index| values.get(index).copied())
    }

    fn steps_until(&self, progress: Duration) -> usize {
        let steps = progress.as_millis() / self.step.as_millis() + 1;
        usize::try_from(steps).unwrap_or(usize::MAX)
    }
}

#[derive(Clone, Copy)]
enum Lengthen {
    Skip(usize),
    Repeat(usize),
}

impl Lengthen {
    fn of<T: Copy>(self, values: &[T]) -> Vec<T> {
        match (self, values.first()) {
            (Self::Skip(steps), _) => values[steps.min(values.len())..].to_vec(),
            (Self::Repeat(steps), Some(&first)) => std::iter::repeat_n(first, steps)
                .chain(values.iter().copied())
                .collect(),
            (Self::Repeat(_), None) => Vec::new(),
        }
    }
}

impl CpuSteps {
    fn of(read: Vec<Option<u32>>) -> Option<Self> {
        let known: Vec<u64> = read
            .iter()
            .flatten()
            .map(|cores| u64::from(*cores))
            .collect();
        if known.is_empty() {
            return None;
        }
        let mean = known.iter().sum::<u64>() / known.len() as u64;
        let mean = u32::try_from(mean).unwrap_or(u32::MAX);
        Some(Self {
            millicores: read
                .into_iter()
                .map(|cores| cores.unwrap_or(mean))
                .collect(),
            mean,
        })
    }
}

#[cfg(test)]
mod tests;
