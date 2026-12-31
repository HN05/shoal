use super::{Forwarding, Target};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunsOf {
    /// The branch its filter names, by default the space's, one without a branch's
    /// linked PR's head or else the repository's default branch.
    #[default]
    Branch,
    Pull(crate::forge::items::reference::ItemInput),
    EveryBranch,
}

impl RunsOf {
    pub fn is_branch(&self) -> bool {
        *self == Self::Branch
    }
}

/// The runs a CI approval approves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovedRuns {
    /// The run this names, by its web URL or the number in it.
    Run(crate::forge::items::reference::ItemInput),
    /// Every run on the head of the PR this names, by default the linked
    /// one.
    Pr(Option<crate::forge::items::reference::ItemInput>),
}

impl ApprovedRuns {
    /// The run or PR these name, if any.
    pub fn item(&self) -> Option<&crate::forge::items::reference::ItemInput> {
        match self {
            Self::Run(run) => Some(run),
            Self::Pr(pr) => pr.as_ref(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CiMethod {
    CheckLog {
        #[serde(flatten)]
        target: super::RepoTarget,
        selection: crate::forge::items::link::Selection,
        check: String,
    },
    /// Rerun failed or cancel running checks on a PR's head; none named means all.
    CiAction {
        #[serde(flatten)]
        target: super::RepoTarget,
        item: Option<crate::forge::items::reference::ItemInput>,
        action: crate::forge::ci::CiAction,
        checks: Vec<String>,
    },
    /// Rerun or cancel one CI workflow run, named by its web URL or the
    /// number in it; `failed` reruns only its failed jobs.
    CiRunAction {
        #[serde(flatten)]
        target: super::RepoTarget,
        run: crate::forge::items::reference::ItemInput,
        action: crate::forge::ci::CiAction,
        failed: bool,
    },
    ViewCiRun {
        #[serde(flatten)]
        target: super::RepoTarget,
        run: crate::forge::items::reference::ItemInput,
    },
    CiRunJobs {
        #[serde(flatten)]
        target: super::RepoTarget,
        run: crate::forge::items::reference::ItemInput,
    },
    CiRunJobLog {
        #[serde(flatten)]
        target: super::RepoTarget,
        run: crate::forge::items::reference::ItemInput,
        job: crate::forge::ci::run_view::JobRef,
    },
    ListCiRuns {
        #[serde(flatten)]
        target: super::RepoTarget,
        #[serde(default, skip_serializing_if = "RunsOf::is_branch")]
        of: RunsOf,
        filter: crate::forge::ci::run_view::RunFilter,
    },
    /// Approve those of `runs` that wait for approval, as the user.
    ApproveCiRuns {
        #[serde(flatten)]
        target: super::RepoTarget,
        runs: ApprovedRuns,
    },
    /// Start a CI workflow run on a branch, by default the one a workflow
    /// file's URL names, the workspace's, or else the repository's default
    /// branch.
    StartCiRun {
        #[serde(flatten)]
        target: super::RepoTarget,
        workflow: Option<String>,
        branch: Option<String>,
        inputs: std::collections::BTreeMap<String, String>,
    },
}

impl CiMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::CheckLog { .. }
            | Self::ViewCiRun { .. }
            | Self::CiRunJobs { .. }
            | Self::CiRunJobLog { .. }
            | Self::ListCiRuns { .. } => true,
            Self::CiAction { .. }
            | Self::CiRunAction { .. }
            | Self::ApproveCiRuns { .. }
            | Self::StartCiRun { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::CheckLog { .. }
            | Self::ViewCiRun { .. }
            | Self::CiRunJobs { .. }
            | Self::CiRunJobLog { .. }
            | Self::ListCiRuns { .. } => true,
            Self::CiAction { .. }
            | Self::CiRunAction { .. }
            | Self::ApproveCiRuns { .. }
            | Self::StartCiRun { .. } => false,
        }
    }
}

impl CiMethod {
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::CheckLog { .. }
            | Self::CiAction { .. }
            | Self::CiRunAction { .. }
            | Self::ViewCiRun { .. }
            | Self::CiRunJobs { .. }
            | Self::CiRunJobLog { .. }
            | Self::ListCiRuns { .. }
            | Self::ApproveCiRuns { .. }
            | Self::StartCiRun { .. } => Forwarding::Online,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::CheckLog { target, .. }
            | Self::CiAction { target, .. }
            | Self::CiRunAction { target, .. }
            | Self::ViewCiRun { target, .. }
            | Self::CiRunJobs { target, .. }
            | Self::CiRunJobLog { target, .. }
            | Self::ListCiRuns { target, .. }
            | Self::ApproveCiRuns { target, .. }
            | Self::StartCiRun { target, .. } => target.named_space().map(Target::Space),
        }
    }
}
