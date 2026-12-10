use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;

use crate::{
    ForgeRepo,
    backends::Routes,
    capability::{Capability, Unsupported},
    ci::{CiAction, JobState, check_state::CheckState},
    numbers::{PullNumber, RunId, RunNumber},
    repo::locator::id,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Run {
    #[serde(skip)]
    pub id: RunId,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<PullNumber>,
    /// A run a PR's `pull_request_target` event started ran on the base
    /// branch's commit instead of this head.
    #[serde(skip)]
    pub pull_head: Option<CommitId>,
    pub state: JobState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<CheckState>,
    #[serde(skip)]
    pub waiting: bool,
    /// When it stopped, or the attempt's number, which tells the latest
    /// attempt's finish from an earlier one's.
    #[serde(skip)]
    pub finish: Option<String>,
    /// Whether it ran on a fork's branch, which no branch of this
    /// repository is, where the forge says.
    #[serde(skip)]
    pub fork: bool,
}

impl Run {
    /// Forges number runs in the order they start.
    pub fn started_after(&self, other: &Run) -> bool {
        self.id > other.id
    }

    pub fn passed(&self) -> bool {
        !self.waiting && self.result == Some(CheckState::Success)
    }

    pub fn title(&self, number: RunNumber) -> String {
        let workflow = self.workflow.as_deref().unwrap_or("CI");
        match &self.branch {
            Some(branch) => format!("{workflow} {} on {branch}", number.selector()),
            None => format!("{workflow} {}", number.selector()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunActed {
    pub url: String,
    pub action: CiAction,
    pub jobs: Vec<String>,
}

impl ForgeRepo {
    pub fn run(&self, input: &str) -> Result<(RunNumber, String)> {
        ensure!(
            id(input).is_some() || input.starts_with("https://") || input.starts_with("http://"),
            "name a CI run by its web URL or the number in it"
        );
        let number = id(input)
            .map(RunNumber::new)
            .or_else(|| self.kind.locate_run(self, input))
            .with_context(|| format!("{input} is not a CI run of {}", self.repository_url()))?;
        Ok((number, self.run_url(number)?))
    }

    pub fn run_url(&self, number: RunNumber) -> Result<String> {
        let route = self.kind.run_route().ok_or(Unsupported {
            forge: self.kind.name(),
            capability: Capability::ReadRuns,
            hint: None,
        })?;
        Ok(format!("{}{route}{number}", self.repository_url()))
    }
}

#[cfg(test)]
mod tests;
