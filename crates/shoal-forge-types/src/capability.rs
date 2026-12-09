//! What a forge can do, named so that a refusal says what the forge lacks.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::{
    ForgeRepo,
    backends::{ForgeKind, Routes, dispatch},
};

states!(Capability: Variants {
    ResolveThreads => "resolve_threads",
    RerunJobs => "rerun_jobs",
    CancelJobs => "cancel_jobs",
    StartRuns => "start_runs",
    ReadRuns => "read_runs",
    ReadJobLogs => "read_job_logs",
    ApproveRuns => "approve_runs",
    ReopenPrs => "reopen_prs",
    Labels => "labels",
    IssueAssignees => "issue_assignees",
    PrAssignees => "pr_assignees",
    IssueMilestones => "issue_milestones",
    PrMilestones => "pr_milestones",
    DraftPrs => "draft_prs",
    Attachments => "attachments",
    Downloads => "downloads",
    MergeCommit => "merge_commit",
    RebaseMerge => "rebase_merge",
    SquashMerge => "squash_merge",
    AutoMerge => "auto_merge",
    MergeAtHead => "merge_at_head",
    AutoMergeAtHead => "auto_merge_at_head",
    UpdateByMerge => "update_by_merge",
    UpdateByRebase => "update_by_rebase",
    ForkPrs => "fork_prs",
    Forks => "forks",
    LineComments => "line_comments",
    ApprovePrs => "approve_prs",
    RequestChanges => "request_changes",
    Reactions => "reactions",
    RevertPrs => "revert_prs",
    RunJobs => "run_jobs",
    MeaningSearch => "meaning_search",
});

impl Capability {
    /// What the capability lets Shoal do, as a verb phrase.
    fn action(self) -> &'static str {
        match self {
            Self::ResolveThreads => "resolve review threads",
            Self::RerunJobs => "rerun CI jobs",
            Self::CancelJobs => "cancel CI jobs",
            Self::StartRuns => "start CI workflow runs",
            Self::ReadRuns => "read CI workflow runs",
            Self::ReadJobLogs => "read CI job logs",
            Self::ApproveRuns => "approve CI runs",
            Self::ReopenPrs => "reopen PRs",
            Self::Labels => "label issues and PRs",
            Self::IssueAssignees => "assign issues",
            Self::PrAssignees => "assign PRs",
            Self::IssueMilestones => "set the milestone of issues",
            Self::PrMilestones => "set the milestone of PRs",
            Self::DraftPrs => "mark PRs as drafts",
            Self::Attachments => "attach files",
            Self::Downloads => "download images and attached files",
            Self::MergeCommit => "merge PRs with a merge commit",
            Self::RebaseMerge => "rebase and merge PRs",
            Self::SquashMerge => "squash and merge PRs",
            Self::AutoMerge => "merge PRs once their checks pass",
            Self::MergeAtHead => "bind a merge to the head commit it read",
            Self::AutoMergeAtHead => {
                "keep an automatic merge bound to the head commit it read until it merges"
            }
            Self::UpdateByMerge => "update PR branches by merging their base",
            Self::UpdateByRebase => "update PR branches by rebasing onto their base",
            Self::ForkPrs => "open PRs from a fork",
            Self::Forks => "fork repositories",
            Self::LineComments => "comment on lines of a PR's diff",
            Self::ApprovePrs => "approve PRs",
            Self::RequestChanges => "request changes on PRs",
            Self::Reactions => "react to issues, PRs and comments",
            Self::RevertPrs => "have the forge revert merged PRs",
            Self::RunJobs => "run CI jobs on this machine",
            Self::MeaningSearch => "search issues and PRs by meaning",
        }
    }
}

/// A request that needs a capability the forge lacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    pub forge: &'static str,
    pub capability: Capability,
    pub hint: Option<&'static str>,
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Shoal cannot {} on {}",
            self.capability.action(),
            self.forge
        )?;
        match self.hint {
            Some(hint) => write!(f, "; {hint}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for Unsupported {}

/// A repository's forge and whether it has each capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Capabilities {
    pub forge: String,
    pub capabilities: Vec<Entry>,
}

impl Capabilities {
    /// What `forge` supports, from whether it has each capability.
    pub fn listed(
        forge: &impl Routes,
        supports: impl IntoIterator<Item = (Capability, Support)>,
    ) -> Self {
        Self {
            forge: forge.name().to_owned(),
            capabilities: supports
                .into_iter()
                .map(|(capability, support)| {
                    let (supported, hint) = match support {
                        Support::Supported => (true, None),
                        Support::Unsupported(hint) => (false, hint),
                    };
                    Entry {
                        capability,
                        supported,
                        hint: hint.map(str::to_owned),
                    }
                })
                .collect(),
        }
    }

    pub fn supports(&self, capability: Capability) -> bool {
        self.capabilities
            .iter()
            .any(|entry| entry.capability == capability && entry.supported)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Entry {
    pub capability: Capability,
    pub supported: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// What `shoal pr revert` does on a forge that cannot revert PRs itself.
pub(crate) const GIT_REVERT: &str =
    "shoal pr revert opens the revert from a new workspace with git revert";

/// What to search with on a forge that cannot search by meaning.
pub(crate) const KEYWORD_SEARCH: &str = "search by keyword with --match keyword, or with --match both, which matches by keyword alone there";

/// Whether a forge has a capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    Supported,
    /// With what to do instead, or why, when the forge's way differs.
    Unsupported(Option<&'static str>),
}

/// What a forge supports, which each forge declares. Where its servers'
/// versions differ, `shoal-forge` asks the server.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub trait Supports: Routes {
    fn support(&self, capability: Capability) -> Support;
}

/// What the repository's forge supports.
impl ForgeRepo {
    pub fn supports(&self, capability: Capability) -> bool {
        self.kind().support(capability) == Support::Supported
    }

    pub fn capabilities(&self) -> Capabilities {
        let kind = self.kind();
        Capabilities::listed(
            &kind,
            Capability::ALL
                .iter()
                .map(|&capability| (capability, kind.support(capability))),
        )
    }
}
