//! A run's curve: what it used in each step of equal length from its start.
use std::{collections::BTreeSet, time::Duration};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{fifo::FifoUse, programs::Programs};

/// The most steps a curve holds, whatever its run's length.
pub const MAX_STEPS: usize = 720;

/// A run's memory, CPU, concurrency and programs over time, in steps of
/// equal length from its start. A run recorded before Shoal kept curves has
/// an empty one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "StoredCurve", into = "StoredCurve")]
#[schemars(with = "StoredCurve")]
pub struct Curve {
    /// How many seconds each step lasts, none in a curve without a step.
    step_seconds: u64,
    /// Each step from the run's start, `None` for one that holds no
    /// reading, as while nothing read the run.
    steps: Vec<Option<Step>>,
}

impl Curve {
    pub(crate) fn new(step_seconds: u64, steps: Vec<Option<Step>>) -> Self {
        Self {
            step_seconds,
            steps,
        }
    }

    /// How long each step lasts.
    pub fn step(&self) -> Duration {
        Duration::from_secs(self.step_seconds)
    }

    /// Each step from the run's start.
    pub fn steps(&self) -> &[Option<Step>] {
        &self.steps
    }

    /// A step's memory shared among its jobs.
    pub fn most_per_job(&self) -> Option<u64> {
        let per_job = |step: &Step| {
            let jobs = u64::from(step.concurrency?.max(1));
            Some(step.memory.div_ceil(jobs))
        };
        self.steps.iter().flatten().filter_map(per_job).max()
    }

    /// The most jobs Shoal let the run run at once, none where it gave it
    /// no concurrency.
    pub fn most_jobs(&self) -> Option<u32> {
        (self.steps.iter().flatten())
            .filter_map(|step| step.concurrency)
            .max()
    }

    pub fn fifo_use(&self) -> FifoUse {
        FifoUse::of_run(self.steps.iter().flatten().map(|step| step.fifo))
    }
}

/// What a run used in one step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The most memory the run held in the step, in bytes, counted as its
    /// peak is.
    pub memory: u64,
    /// The CPU the run used on average in the step, in thousandths of a
    /// core; `None` where nothing read its CPU.
    pub millicores: Option<u32>,
    /// The most jobs Shoal let the run run at once in the step; `None`
    /// where Shoal gave it no concurrency.
    pub concurrency: Option<u32>,
    /// The most processes of each program a reading found in the step, as
    /// [`Programs`] bounds them.
    pub programs: Programs,
    pub fifo: FifoUse,
}

/// A [`Curve`] as it is stored and sent. It names each program once, and
/// each step is the array `[memory, millicores, concurrency, programs, fifo]`,
/// its programs as pairs of a name's index and a count, since a long run's
/// curve holds hundreds of steps.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredCurve {
    step_seconds: u64,
    programs: Vec<String>,
    steps: Vec<Option<StoredStep>>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredStep(u64, Option<u32>, Option<u32>, Vec<(u32, u32)>, FifoUse);

impl TryFrom<StoredCurve> for Curve {
    type Error = String;

    fn try_from(stored: StoredCurve) -> Result<Self, String> {
        let named = |index: u32| {
            let name = usize::try_from(index)
                .ok()
                .and_then(|i| stored.programs.get(i));
            name.cloned()
                .ok_or_else(|| format!("a curve names no program {index}"))
        };
        let step = |StoredStep(memory, millicores, concurrency, programs, fifo)| {
            let programs = (programs.into_iter())
                .map(|(index, count)| Ok((named(index)?, count)))
                .collect::<Result<_, String>>()?;
            Ok::<_, String>(Step {
                memory,
                millicores,
                concurrency,
                programs,
                fifo,
            })
        };
        let steps = (stored.steps.into_iter())
            .map(|stored| stored.map(step).transpose())
            .collect::<Result<_, _>>()?;
        Ok(Self::new(stored.step_seconds, steps))
    }
}

impl From<Curve> for StoredCurve {
    fn from(curve: Curve) -> Self {
        let names: BTreeSet<&String> = (curve.steps.iter().flatten())
            .flat_map(|step| step.programs.keys())
            .collect();
        let programs: Vec<String> = names.into_iter().cloned().collect();
        let index = |name: &String| {
            let found = programs.binary_search(name).expect("each name is listed");
            u32::try_from(found).expect("a curve names few programs")
        };
        let step = |step: &Step| {
            let named = (step.programs.iter()).map(|(name, count)| (index(name), *count));
            StoredStep(
                step.memory,
                step.millicores,
                step.concurrency,
                named.collect(),
                step.fifo,
            )
        };
        let steps = (curve.steps.iter())
            .map(|kept| kept.as_ref().map(step))
            .collect();
        Self {
            step_seconds: curve.step_seconds,
            programs,
            steps,
        }
    }
}

#[cfg(test)]
mod tests;
