use super::GitHub;
use crate::capability::{Capability, Support, Supports};

impl Supports for GitHub {
    fn support(&self, capability: Capability) -> Support {
        match capability {
            Capability::AutoMergeAtHead => Support::Unsupported(Some(
                "GitHub keeps an automatic merge set after a push from an account with write access, and documents no check of the expected head after it sets one",
            )),
            Capability::LabelHeads => Support::Unsupported(Some(
                "Shoal reads which head a label was added at only from Forgejo's timeline",
            )),
            Capability::MarkMerged => Support::Unsupported(Some(
                "GitHub marks a PR merged on its own once its base branch holds the PR's head commit",
            )),
            Capability::ExclusiveLabels => {
                Support::Unsupported(Some("GitHub labels are never exclusive"))
            }
            Capability::RunJobs
            | Capability::ResolveThreads
            | Capability::RerunJobs
            | Capability::CancelJobs
            | Capability::StartRuns
            | Capability::ReadRuns
            | Capability::ReadJobLogs
            | Capability::ApproveRuns
            | Capability::ReopenPrs
            | Capability::Labels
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
            | Capability::RevertPrs
            | Capability::LabelEvents
            | Capability::MeaningSearch => Support::Supported,
        }
    }
}
