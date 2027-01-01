use shoal_protocol::alerts::AlertKind;

use super::Source;
use crate::alerts::{NewAlert, Received, Sender};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    Coordinator(Source),
    Machine,
    User,
}

impl Audience {
    pub fn of(alert: &NewAlert) -> Self {
        match of_kind(alert.kind) {
            Self::Coordinator(_) if alert.about.name.is_none() => Self::User,
            Self::Machine if alert.about.id.is_some() => Self::User,
            audience => audience,
        }
    }
}

pub fn gives_way(received: &Received<'_>) -> bool {
    received.sender == Sender::Shoal
        && !received.wakes
        && received.space_id.is_none()
        && of_kind(received.kind()) == Audience::Machine
}

fn of_kind(kind: AlertKind) -> Audience {
    match kind {
        AlertKind::AgentExited
        | AlertKind::AgentStopped
        | AlertKind::TurnFailed
        | AlertKind::StartWarned
        | AlertKind::IssueShared
        | AlertKind::StartFailed
        | AlertKind::PreparationFailed => Audience::Coordinator(Source::Daemon),
        AlertKind::Message | AlertKind::SpaceDone | AlertKind::SpaceBlocked => {
            Audience::Coordinator(Source::Agent)
        }
        AlertKind::LoadWarning
        | AlertKind::CachesEmptied
        | AlertKind::ResultsDeleted
        | AlertKind::DiskOutputsReset
        | AlertKind::SystemShutdown
        | AlertKind::DaemonStopped
        | AlertKind::HandedOver
        | AlertKind::KeepAwakeFailed
        | AlertKind::SeedFailed
        | AlertKind::RunnerFailed
        | AlertKind::JobCutOff
        | AlertKind::WorkStopped
        | AlertKind::UpdateFailed
        | AlertKind::Rollout
        | AlertKind::HubRefused => Audience::Machine,
        AlertKind::OutputsReset
        | AlertKind::ConfigIgnored
        | AlertKind::ReadEnded
        | AlertKind::ChatMessageUnsent
        | AlertKind::BlockersChanged
        | AlertKind::SpaceReparented
        | AlertKind::LeaseTaken
        | AlertKind::AlertRenumbered
        | AlertKind::SpaceRenumbered
        | AlertKind::WorktreeRenumbered
        | AlertKind::AgentSwitched
        | AlertKind::AgentLimited
        | AlertKind::ApprovalRequested
        | AlertKind::ApprovalWithdrawn
        | AlertKind::PushFailed
        | AlertKind::ThreadPosted
        | AlertKind::ThreadForwarded
        | AlertKind::ThreadResolved
        | AlertKind::ThreadInvited
        | AlertKind::ResourceBusy
        | AlertKind::PortConflict
        | AlertKind::AgentResumed
        | AlertKind::RecoveryBlocked
        | AlertKind::MoveFinished
        | AlertKind::SpaceMoved
        | AlertKind::SpaceRemoved
        | AlertKind::CleanupFailed
        | AlertKind::RemovalFailed
        | AlertKind::StopFailed
        | AlertKind::HookFailed
        | AlertKind::GateUnavailable
        | AlertKind::ApprovalDecided
        | AlertKind::ReviewRequested
        | AlertKind::ReviewCancelled
        | AlertKind::ReviewFinished
        | AlertKind::ReadyMarked
        | AlertKind::PrEnded
        | AlertKind::GateDecided
        | AlertKind::IdleWake
        | AlertKind::WakeTimer
        | AlertKind::WatchChanged
        | AlertKind::TurnRetried
        | AlertKind::JournalBounded
        | AlertKind::SpaceAbsorbed
        | AlertKind::BaseChanged
        | AlertKind::BranchesConflict
        | AlertKind::ItemActivity
        | AlertKind::QueueStarted
        | AlertKind::QueueFailed
        | AlertKind::ForgeLimited
        | AlertKind::RepositoryRemoved
        | AlertKind::TrustLeft
        | AlertKind::StateReportFailed
        | AlertKind::EnvironmentProblem
        | AlertKind::SyncFailed
        | AlertKind::AccessStalled
        | AlertKind::JobsRerun
        | AlertKind::MergeQueueStopped
        | AlertKind::UnassignFailed
        | AlertKind::ReleaseFailed
        | AlertKind::SpaceConflict
        | AlertKind::HubExpired
        | AlertKind::HubPackageRefused
        | AlertKind::SpaceDiverged
        | AlertKind::MachineUnreachable
        | AlertKind::HandoverFailed
        | AlertKind::SpacesTakenOver
        | AlertKind::SharedFileKept
        | AlertKind::SharedRepositoryFailed
        | AlertKind::RevertEnded
        | AlertKind::PullOpeningEnded
        | AlertKind::UnmergeEnded
        | AlertKind::MergeEnded
        | AlertKind::CommandEnded
        | AlertKind::SeedImageDiffers
        | AlertKind::WorktreeRemoved
        | AlertKind::CommandRunsLong
        | AlertKind::WorktreeMerged => Audience::User,
    }
}

#[cfg(test)]
mod tests;
