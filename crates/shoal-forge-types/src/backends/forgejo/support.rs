use super::Forgejo;
use crate::capability::{self, Capability, Support, Supports};

const RUNNER_RELEASE: &str = "that needs Forgejo 15 or later";

impl Supports for Forgejo {
    fn support(&self, capability: Capability) -> Support {
        match capability {
            Capability::RevertPrs => Support::Unsupported(Some(capability::GIT_REVERT)),
            // Forgejo resolves threads only in its web UI, which Shoal does not sign in to.
            Capability::ResolveThreads => Support::Unsupported(Some("reply in the thread instead")),
            Capability::RerunJobs => Support::Unsupported(Some(
                "that needs Forgejo 17 or later; rerun them from the web UI, push a fix, or start a new run with shoal ci run",
            )),
            // Forgejo approves runs only through a web UI route.
            Capability::ApproveRuns => Support::Unsupported(Some("approve them in the web UI")),
            Capability::RunJobs => Support::Unsupported(Some(RUNNER_RELEASE)),
            Capability::MeaningSearch => Support::Unsupported(Some(capability::KEYWORD_SEARCH)),
            Capability::AutoMergeAtHead => Support::Unsupported(Some(
                "Forgejo checks the head only when it sets an automatic merge, which then merges the head the PR has once checks pass",
            )),
            Capability::CancelJobs
            | Capability::StartRuns
            | Capability::ReadRuns
            | Capability::ReadJobLogs
            | Capability::ReopenPrs
            | Capability::Labels
            | Capability::ExclusiveLabels
            | Capability::IssueAssignees
            | Capability::PrAssignees
            | Capability::IssueMilestones
            | Capability::PrMilestones
            | Capability::DraftPrs
            | Capability::Attachments
            | Capability::Downloads
            | Capability::MergeCommit
            | Capability::RebaseMerge
            | Capability::SquashMerge
            | Capability::AutoMerge
            | Capability::MergeAtHead
            | Capability::UpdateByMerge
            | Capability::UpdateByRebase
            | Capability::ForkPrs
            | Capability::Forks
            | Capability::LineComments
            | Capability::ApprovePrs
            | Capability::RequestChanges
            | Capability::Reactions
            | Capability::MarkMerged
            | Capability::LabelEvents
            | Capability::LabelHeads => Support::Supported,
        }
    }
}
