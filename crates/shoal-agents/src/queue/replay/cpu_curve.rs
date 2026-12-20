use std::time::Duration;

use shoal_curves::Curve;

/// The cores a run used over its recorded run, step by step from its
/// start, in thousandths of a core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CpuCurve {
    step: Duration,
    /// Each step's millicores; a step nothing read takes the mean of those
    /// read.
    millicores: Vec<u32>,
    mean: u32,
}

impl CpuCurve {
    /// The CPU `curve` recorded, none where nothing read its CPU.
    pub fn of(curve: &Curve) -> Option<Self> {
        let read: Vec<Option<u32>> = (curve.steps().iter())
            .map(|step| step.as_ref().and_then(|step| step.millicores))
            .collect();
        let known: Vec<u64> = read
            .iter()
            .flatten()
            .map(|cores| u64::from(*cores))
            .collect();
        if known.is_empty() || curve.step().is_zero() {
            return None;
        }
        let mean = known.iter().sum::<u64>() / known.len() as u64;
        let mean = u32::try_from(mean).unwrap_or(u32::MAX);
        Some(Self {
            step: curve.step(),
            millicores: read
                .into_iter()
                .map(|cores| cores.unwrap_or(mean))
                .collect(),
            mean,
        })
    }

    /// A run that used `millicores` throughout.
    #[cfg(test)]
    pub(crate) fn steady(millicores: u32) -> Self {
        Self {
            step: Duration::from_secs(1),
            millicores: Vec::new(),
            mean: millicores,
        }
    }

    /// A run that used `millicores` at each `step` in turn.
    #[cfg(test)]
    pub(crate) fn of_steps(step: Duration, millicores: Vec<u32>) -> Self {
        let mean = millicores.iter().sum::<u32>() / millicores.len().max(1) as u32;
        Self {
            step,
            millicores,
            mean,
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
        let millicores = match runs_for < recorded {
            true => {
                let skipped = steps(recorded - runs_for).min(self.millicores.len());
                self.millicores[skipped..].to_vec()
            }
            false => match self.millicores.first() {
                Some(&first) => std::iter::repeat_n(first, steps(runs_for - recorded))
                    .chain(self.millicores.iter().copied())
                    .collect(),
                None => Vec::new(),
            },
        };
        Self {
            millicores,
            ..self.clone()
        }
    }

    /// The millicores it used `progress` into its recorded run, its mean
    /// past the curve's end.
    pub fn at(&self, progress: Duration) -> u32 {
        let index = progress.as_millis() / self.step.as_millis();
        (usize::try_from(index).ok())
            .and_then(|index| self.millicores.get(index).copied())
            .unwrap_or(self.mean)
    }

    /// The millicores it used on average.
    pub fn mean(&self) -> u32 {
        self.mean
    }
}

#[cfg(test)]
mod tests;
