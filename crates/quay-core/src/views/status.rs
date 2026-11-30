//! The one status a thread shows: what most needs the user, else what its
//! agent is doing.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    approvals::{ApprovalRequest, DecisionStatus},
    state::WorkspaceState,
    subscriptions::records::{ActivityState, SpaceRecord},
    threads::{Holder, Thread},
    time::UnixTime,
};

use crate::replica::Replica;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The user decides an approval request of the space.
    PendingApproval,
    /// The space asks the user a question, or its agent waits for the user.
    AwaitingInput,
    Failed,
    Blocked,
    Working,
    Queued,
    ReadyForReview,
    Done,
    Stopped,
    Idle,
}

/// How a shell colours a status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// It needs the user.
    Attention,
    Active,
    Success,
    Danger,
    Muted,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::PendingApproval => "Pending approval",
            Self::AwaitingInput => "Awaiting input",
            Self::Failed => "Failed",
            Self::Blocked => "Blocked",
            Self::Working => "Working",
            Self::Queued => "Queued",
            Self::ReadyForReview => "Ready for review",
            Self::Done => "Done",
            Self::Stopped => "Stopped",
            Self::Idle => "Idle",
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            Self::PendingApproval | Self::AwaitingInput | Self::ReadyForReview => Tone::Attention,
            Self::Working | Self::Queued => Tone::Active,
            Self::Done => Tone::Success,
            Self::Failed | Self::Blocked => Tone::Danger,
            Self::Stopped | Self::Idle => Tone::Muted,
        }
    }
}

/// The status of `record`, among the records of `replica`.
pub(crate) fn status(record: &SpaceRecord, replica: &Replica) -> Status {
    let space = &record.space;
    let activity = record.agent.as_ref().map(|agent| agent.state);
    let failed = activity == Some(ActivityState::Failed)
        || (space.worktree.as_ref()).is_some_and(|tree| tree.state == WorkspaceState::Failed);
    let decides = replica
        .approvals()
        .any(|request| user_decides(request, &space.id));
    let asked = replica.threads().any(|thread| asks_user(thread, &space.id));
    if decides {
        Status::PendingApproval
    } else if asked || activity == Some(ActivityState::Waiting) {
        Status::AwaitingInput
    } else if failed {
        Status::Failed
    } else if (space.progress.as_ref()).is_some_and(|progress| progress.blocked()) {
        Status::Blocked
    } else if matches!(
        activity,
        Some(ActivityState::Working | ActivityState::Starting)
    ) {
        Status::Working
    } else if activity == Some(ActivityState::Queued) {
        Status::Queued
    } else if space.done() {
        Status::Done
    } else if !space.review.is_empty() {
        Status::ReadyForReview
    } else if activity == Some(ActivityState::Stopped) {
        Status::Stopped
    } else {
        Status::Idle
    }
}

/// Whether the user decides `request`, a pending request of `space`.
pub(crate) fn user_decides(request: &ApprovalRequest, space: &SpaceId) -> bool {
    request.space_id == *space
        && request.status == DecisionStatus::Pending
        && request.decider.is_none()
}

/// Whether `thread`, a thread of `space`, waits for the user's answer.
pub(crate) fn asks_user(thread: &Thread, space: &SpaceId) -> bool {
    thread.space_id == *space && thread.holder == Holder::User && thread.resolution.is_none()
}

/// When `record` last changed in a way the user sees: it started, its agent
/// reported, or its progress moved.
pub(crate) fn last_activity(record: &SpaceRecord) -> UnixTime {
    let space = &record.space;
    let agent = record.agent.as_ref().and_then(|agent| agent.since);
    let progress = space.progress.as_ref().map(|progress| progress.updated_at);
    [Some(space.started_at), agent, progress]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(space.started_at)
}

#[cfg(test)]
mod tests;
