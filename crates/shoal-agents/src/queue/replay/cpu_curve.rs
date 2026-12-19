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
