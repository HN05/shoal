use super::{Verdict, present, settled_space};
use crate::model::{PreparationWait, Space};
use crate::space_state::{AgentStage, Claim, Presence, StartKind};
use crate::state::{AgentState, WorkspaceState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentEvent {
    Stop,
    Restart,
    Resume,
    IdleSleep,
    ProtectBetweenTurns,
}

impl AgentEvent {
    pub fn judge(self, space: &Space) -> Verdict {
        let state = &space.space_state;
        match self {
            Self::Stop => stop(space),
            Self::Restart if state.agent == AgentStage::Restarting => Verdict::CheckEffects,
            Self::Restart => present(restartable(&state.agent)),
            Self::Resume => resume(space, state.runs()),
            Self::IdleSleep | Self::ProtectBetweenTurns => {
                present(self.accepts_turn(state.agent.turn()))
            }
        }
    }

    pub fn accepts_turn(self, turn: Option<AgentState>) -> bool {
        match self {
            Self::IdleSleep | Self::ProtectBetweenTurns => turn == Some(AgentState::Idle),
            Self::Restart => turn.is_some(),
            Self::Resume => turn == Some(AgentState::Idle),
            Self::Stop => true,
        }
    }
}

pub fn restartable(agent: &AgentStage) -> bool {
    matches!(agent, AgentStage::Running { .. } | AgentStage::Restarting)
}

pub fn bulk_stop(space: &Space, converting: bool, targeted: bool, cancels: bool) -> bool {
    let settled = space
        .worktree()
        .is_none_or(|w| matches!(w.state, WorkspaceState::Ready | WorkspaceState::Failed));
    (settled || converting) && targeted || cancels && awaits_preparation(space)
}

fn awaits_preparation(space: &Space) -> bool {
    space
        .worktree()
        .and_then(|w| w.preparation_waits.as_ref())
        .is_some_and(|wait| *wait != PreparationWait::Stopped)
}

fn stop(space: &Space) -> Verdict {
    let state = &space.space_state;
    if state.retention.contains(&Claim::Converting)
        || space
            .worktree()
            .is_some_and(|w| w.preparation_waits.is_some())
    {
        return Verdict::Accepted;
    }
    match settled_space(space) {
        Verdict::Accepted => present(
            state.live()
                || state.retention.contains(&Claim::AgentSaved)
                || matches!(
                    state.agent,
                    AgentStage::Queued { .. }
                        | AgentStage::Starting {
                            start: StartKind::Restore
                        }
                ),
        ),
        other => other,
    }
}

pub fn resume(space: &Space, runs: bool) -> Verdict {
    if let Some(worktree) = space.worktree()
        && let Some(hold) = worktree.preparation_hold(runs)
    {
        return Verdict::Refused(
            super::StateReason::Preparing,
            anyhow::anyhow!(hold.refusal(&space.name, space.number)),
        );
    }
    let state = &space.space_state;
    if AgentEvent::Resume.accepts_turn(state.agent.turn()) {
        return Verdict::CheckEffects;
    }
    present(
        state.presence == Presence::Ready
            && matches!(
                state.agent,
                AgentStage::Failed
                    | AgentStage::Stopped { .. }
                    | AgentStage::Asleep { .. }
                    | AgentStage::Queued {
                        start: StartKind::Restore
                    }
                    | AgentStage::Starting {
                        start: StartKind::Restore
                    }
            ),
    )
}
