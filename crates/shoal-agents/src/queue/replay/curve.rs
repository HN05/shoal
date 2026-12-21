use std::time::Duration;

use shoal_curves::Curve;

/// The memory and CPU a run used over its recorded run, step by step from
/// its start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCurve {
    step: Duration,
    /// Each step's most bytes; a step nothing read holds what the step
    /// before it held, and the steps before the first reading hold that
    /// reading.
    memory: Vec<u64>,
    /// None where nothing read its CPU.
    cpu: Option<CpuSteps>,
}

/// Each step's thousandths of a core; a step nothing read takes the mean
/// of those read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CpuSteps {
    millicores: Vec<u32>,
    mean: u32,
}

impl RunCurve {
    /// What `curve` recorded, none where it read nothing.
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
        })
    }

    /// A run that used `millicores` throughout, and memory as its peak
    /// says.
    #[cfg(test)]
    pub(crate) fn steady(millicores: u32) -> Self {
        Self {
            step: Duration::from_secs(1),
            memory: Vec::new(),
            cpu: Some(CpuSteps {
                millicores: Vec::new(),
                mean: millicores,
            }),
        }
    }

    /// A run that used `millicores` at each `step` in turn.
    #[cfg(test)]
    pub(crate) fn of_steps(step: Duration, millicores: Vec<u32>) -> Self {
        Self {
            step,
            memory: Vec::new(),
            cpu: CpuSteps::of(millicores.into_iter().map(Some).collect()),
        }
    }

    /// A run that held `memory` at each `step` in turn and read no CPU.
    #[cfg(test)]
    pub(crate) fn of_memory(step: Duration, memory: Vec<u64>) -> Self {
        Self {
            step,
            memory,
            cpu: None,
        }
    }

    /// The curve of a run that ends as its recorded run of `recorded` did,
    /// but takes `runs_for`: a shorter run skips the curve's start, and a
    /// longer one begins with its first step for the time it adds.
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
        }
    }

    /// The millicores it used `progress` into its recorded run, its mean
    /// past the curve's end; none where nothing read its CPU.
    pub fn cpu_at(&self, progress: Duration) -> Option<u32> {
        let cpu = self.cpu.as_ref()?;
        Some(self.index(progress, &cpu.millicores).unwrap_or(cpu.mean))
    }

    /// The millicores it used on average, none where nothing read its CPU.
    pub fn mean_cpu(&self) -> Option<u32> {
        self.cpu.as_ref().map(|cpu| cpu.mean)
    }

    /// The bytes it held `progress` into its recorded run, its last step's
    /// past the curve's end; none where the curve keeps no memory.
    pub fn memory_at(&self, progress: Duration) -> Option<u64> {
        (self.index(progress, &self.memory)).or_else(|| self.memory.last().copied())
    }

    /// The most bytes it held up to `progress` into its recorded run, none
    /// where the curve keeps no memory.
    pub fn most_until(&self, progress: Duration) -> Option<u64> {
        let steps = self.steps_until(progress).min(self.memory.len());
        self.memory[..steps].iter().copied().max()
    }

    fn index<T: Copy>(&self, progress: Duration, values: &[T]) -> Option<T> {
        let index = progress.as_millis() / self.step.as_millis();
        (usize::try_from(index).ok()).and_then(|index| values.get(index).copied())
    }

    /// How many steps `progress` reaches into, the step it is in included.
    fn steps_until(&self, progress: Duration) -> usize {
        let steps = progress.as_millis() / self.step.as_millis() + 1;
        usize::try_from(steps).unwrap_or(usize::MAX)
    }
}

/// How a curve's steps change for a run of another length.
#[derive(Clone, Copy)]
enum Lengthen {
    /// Skip this many of the first steps.
    Skip(usize),
    /// Repeat the first step this many more times.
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
    /// The steps of `read`, none where none of them was read.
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
