//! A run's curve: what it used in each step of equal length from its start.
use std::{collections::BTreeMap, time::Duration};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The most steps a curve holds, whatever its run's length.
pub const MAX_STEPS: usize = 720;

/// The programs running in a run's processes, by executable name alone,
/// with how many processes run each.
pub type Programs = BTreeMap<String, u32>;

/// A run's memory, CPU, concurrency and programs over time, in steps of
/// equal length from its start. A run recorded before Shoal kept curves has
/// an empty one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
}

/// What a run used in one step. It is stored as the array
/// `[memory, millicores, concurrency, programs]`, since a long run's curve
/// holds hundreds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "StoredStep", into = "StoredStep")]
#[schemars(with = "StoredStep")]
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
    /// The most processes of each program a reading found in the step.
    pub programs: Programs,
}

/// A [`Step`] as JSON holds it.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredStep(u64, Option<u32>, Option<u32>, Programs);

impl From<StoredStep> for Step {
    fn from(StoredStep(memory, millicores, concurrency, programs): StoredStep) -> Self {
        Self {
            memory,
            millicores,
            concurrency,
            programs,
        }
    }
}

impl From<Step> for StoredStep {
    fn from(step: Step) -> Self {
        Self(
            step.memory,
            step.millicores,
            step.concurrency,
            step.programs,
        )
    }
}

#[cfg(test)]
mod tests;
