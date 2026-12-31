use super::AlertKind;

impl AlertKind {
    /// Whether an alert of this kind starts its recipient's next turn by
    /// default. One that does not arrives with the recipient's next
    /// activity. An alert's sender may decide otherwise for one alert.
    pub const fn wakes(self) -> bool {
        match self {
            Self::Message
            | Self::LoadWarning
            | Self::CachesEmptied
            | Self::ResultsDeleted
            | Self::OutputsReset
            | Self::DiskOutputsReset
            | Self::ConfigIgnored
            | Self::ReadEnded
            | Self::ChatMessageUnsent
            | Self::BlockersChanged
            | Self::SpaceReparented
            | Self::LeaseTaken
            | Self::AlertRenumbered
            | Self::SpaceRenumbered
            | Self::WorktreeRenumbered
            | Self::AgentSwitched
            | Self::AgentLimited => false,
            Self::ApprovalRequested
            | Self::ApprovalWithdrawn
            | Self::PushFailed
            | Self::ThreadPosted
            | Self::SavesKeptAside
            | Self::ThreadForwarded
            | Self::ThreadResolved
            | Self::ThreadInvited
            | Self::ResourceBusy
            | Self::PortConflict
            | Self::AgentExited
            | Self::AgentStopped
            | Self::AgentResumed
            | Self::RecoveryBlocked
            | Self::MoveFinished
            | Self::SpaceMoved
            | Self::SpaceRemoved
            | Self::SpaceDone
            | Self::SpaceBlocked
            | Self::CleanupFailed
            | Self::RemovalFailed
            | Self::StopFailed
            | Self::HookFailed
            | Self::GateUnavailable
            | Self::ApprovalDecided
            | Self::ReviewRequested
            | Self::ReviewCancelled
            | Self::ReviewFinished
            | Self::ReadyMarked
            | Self::PrEnded
            | Self::GateDecided
            | Self::IdleWake
            | Self::WakeTimer
            | Self::TurnRetried
            | Self::JournalBounded
            | Self::SpaceAbsorbed
            | Self::BaseChanged
            | Self::BranchesConflict
            | Self::ItemActivity
            | Self::QueueStarted
            | Self::QueueFailed
            | Self::StartWarned
            | Self::IssueShared
            | Self::StartFailed
            | Self::PreparationFailed
            | Self::SeedFailed
            | Self::ForgeLimited
            | Self::SystemShutdown
            | Self::DaemonStopped
            | Self::HandedOver
            | Self::KeepAwakeFailed
            | Self::RepositoryRemoved
            | Self::TrustLeft
            | Self::TurnFailed
            | Self::StateReportFailed
            | Self::EnvironmentProblem
            | Self::SyncFailed
            | Self::UpdateFailed
            | Self::AccessStalled
            | Self::RunnerFailed
            | Self::JobsRerun
            | Self::JobCutOff
            | Self::WorkStopped
            | Self::MergeQueueStopped
            | Self::UnassignFailed
            | Self::ReleaseFailed
            | Self::HubRefused
            | Self::SpaceConflict
            | Self::HubExpired
            | Self::HubPackageRefused
            | Self::SpaceDiverged
            | Self::MachineUnreachable
            | Self::HandoverFailed
            | Self::SpacesTakenOver
            | Self::SharedFileKept
            | Self::SharedRepositoryFailed
            | Self::Rollout
            | Self::RevertEnded
            | Self::PullOpeningEnded
            | Self::UnmergeEnded
            | Self::MergeEnded
            | Self::CommandEnded
            | Self::SeedImageDiffers
            | Self::WorktreeRemoved
            | Self::WorktreeMerged
            | Self::CommandRunsLong
            | Self::WatchChanged => true,
        }
    }
}
