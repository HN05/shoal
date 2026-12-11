use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    approvals::ApprovalRequest,
    space_state::{AgentStage, Presence},
    state::AgentState,
    subscriptions::records::SpaceRecord,
    threads::Thread,
    time::UnixTime,
};

use crate::replica::Replica;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    PendingApproval,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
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

pub(crate) fn status(record: &SpaceRecord, replica: &Replica) -> Status {
    let space = &record.space;
    let state = &space.space_state;
    let decides = replica
        .approvals()
        .any(|request| user_decides(request, &space.id));
    let asked = replica.threads().any(|thread| asks_user(thread, &space.id));
    if decides {
        Status::PendingApproval
    } else if asked || state.agent.turn() == Some(AgentState::Waiting) {
        Status::AwaitingInput
    } else if state.presence == Presence::Failed || state.agent == AgentStage::Failed {
        Status::Failed
    } else if state.work.blocked {
        Status::Blocked
    } else if works(&state.agent) {
        Status::Working
    } else if matches!(state.agent, AgentStage::Queued { .. }) {
        Status::Queued
    } else if state.work.done.is_some() {
        Status::Done
    } else if !space.review.is_empty() {
        Status::ReadyForReview
    } else if matches!(state.agent, AgentStage::Stopped { .. }) {
        Status::Stopped
    } else {
        Status::Idle
    }
}

fn works(agent: &AgentStage) -> bool {
    matches!(
        agent,
        AgentStage::Running {
            turn: Some(AgentState::Working)
        } | AgentStage::Starting { .. }
    )
}

pub(crate) fn user_decides(request: &ApprovalRequest, space: &SpaceId) -> bool {
    request.space_id == *space && request.waits_for_user()
}

pub(crate) fn asks_user(thread: &Thread, space: &SpaceId) -> bool {
    thread.space_id == *space && thread.waits_for_user()
}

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
