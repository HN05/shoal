use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;

use crate::{
    ci::{JobState, check_state::CheckState, checks::CheckLog, run_action::Run},
    numbers::JobId,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunJob {
    pub id: JobId,
    pub name: String,
    pub state: JobState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<CheckState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip)]
    pub attempt: Option<u64>,
    #[serde(skip)]
    pub handle: Option<String>,
    /// When a runner started it and when it ended, as the forge writes
    /// them, where it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunView {
    #[serde(flatten)]
    pub run: Run,
    pub jobs: Vec<RunJob>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logs: Vec<CheckLog>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

impl RunView {
    pub fn new(mut run: Run, jobs: Vec<RunJob>) -> Self {
        if run.state == JobState::Failed {
            run.state = stopped_run_state(&jobs);
            run.result = stopped_run_result(run.state, run.result);
        }
        Self {
            run,
            jobs,
            logs: Vec::new(),
            errors: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobRef {
    Id(JobId),
    Name(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunFilter {
    pub branch: Option<String>,
    pub workflow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
    pub limit: usize,
}

pub fn still_failing(runs: Vec<Run>) -> Vec<Run> {
    let mut seen = std::collections::HashSet::new();
    (runs.into_iter())
        .filter(|run| seen.insert((run.workflow.clone(), run.branch.clone())))
        .filter(|run| run.state == JobState::Failed)
        .collect()
}

pub fn stopped_run_state(jobs: &[RunJob]) -> JobState {
    let failed = jobs.iter().any(|job| job.state == JobState::Failed);
    let cancelled = jobs.iter().any(|job| job.state == JobState::Cancelled);
    match (failed, cancelled) {
        (false, true) => JobState::Cancelled,
        _ => JobState::Failed,
    }
}

/// A forge reports a run cancelled when a failed job cancelled the others.
fn stopped_run_result(state: JobState, result: Option<CheckState>) -> Option<CheckState> {
    match (state, result) {
        (JobState::Cancelled, _) => Some(CheckState::Cancelled),
        (_, Some(CheckState::Cancelled) | None) => Some(CheckState::Failure),
        (_, result) => result,
    }
}

#[cfg(test)]
mod tests;
