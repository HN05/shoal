//! What the wrapper does with what an ACP agent's session sends: pure
//! decisions over its messages.
use std::time::Duration;

use shoal_acp::{
    Permission, PermissionAnswer, PermissionKind, PlanStep, StepStatus, StopReason, TurnError,
};
use shoal_protocol::{
    approvals::{ApprovalRequest, DecisionStatus},
    progress::{self, ProgressChange, StepState},
    tool_calls::ToolCall,
};

/// The first prompt of a session: the task, after the instructions when the
/// agent did not take them as its system prompt; none when there is
/// neither.
pub(super) fn first_prompt(
    instructions: &str,
    prompt: Option<&str>,
    took_instructions: bool,
) -> Option<String> {
    let instructions = (!took_instructions).then_some(instructions);
    let parts: Vec<&str> = [instructions, prompt]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// How long the wrapper waits before it looks for updates again after
/// `earlier` wakes in a row found none to take: a second at first, doubling
/// up to half a minute, so a wake that stays due does not spin.
pub(super) fn empty_wake_delay(earlier: u32) -> Duration {
    const FIRST: Duration = Duration::from_secs(1);
    const MAX: Duration = Duration::from_secs(30);
    FIRST.saturating_mul(2u32.saturating_pow(earlier)).min(MAX)
}

/// The final message of a turn in which the agent said `message`, as the
/// hooks of other agents report it; none when it said nothing.
pub(super) fn final_message(message: &str) -> Option<String> {
    let reported = crate::agent_hooks::turns::reported_message(message);
    (!reported.is_empty()).then(|| reported.to_owned())
}

/// How a prompt's turn ended, for the reports that follow it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ended {
    /// The agent ended the turn, which leaves it idle.
    Idle,
    /// The agent refused to continue, which leaves it idle and tells the
    /// coordinator.
    Refused,
    /// The client cancelled the turn, for an interrupt or a stop, which
    /// records the turn's end itself.
    Cancelled,
    /// The agent answered with an error Shoal cannot classify.
    Failed(String),
    /// The connection ended first, as when the agent exits.
    Disconnected,
}

impl Ended {
    /// Whether the agent answered the turn's prompt, which it therefore
    /// received.
    pub(super) fn answered(&self) -> bool {
        !matches!(self, Self::Disconnected)
    }
}

pub(super) fn ended(result: &Result<StopReason, TurnError>) -> Ended {
    match result {
        Ok(StopReason::Refusal) => Ended::Refused,
        Ok(StopReason::Cancelled) => Ended::Cancelled,
        Ok(StopReason::EndTurn | StopReason::MaxTokens | StopReason::MaxTurnRequests) => {
            Ended::Idle
        }
        Err(error @ TurnError::Agent { .. }) => Ended::Failed(error.to_string()),
        Err(TurnError::Disconnected(_)) => Ended::Disconnected,
    }
}

/// The space's progress steps for the agent's plan, as the plan hooks of
/// other agents set them; none when no step has a name a step can take.
pub(super) fn steps(plan: Vec<PlanStep>) -> Option<ProgressChange> {
    let steps = plan
        .into_iter()
        .map(|step| progress::PlanStep {
            name: step.content,
            state: match step.status {
                StepStatus::Pending => StepState::Pending,
                StepStatus::InProgress => StepState::Active,
                StepStatus::Completed => StepState::Done,
            },
            key: None,
        })
        .collect();
    crate::agent_hooks::plan::single_lines(ProgressChange::Steps(steps))
}

/// The tool call a permission request asks to make, as the daemon decides
/// it.
pub(super) fn tool_call(request: &Permission) -> ToolCall {
    ToolCall::new(
        &request.tool_call_id,
        &request.session_id,
        request.title.as_deref(),
        request.kind.as_deref(),
        request.input.as_ref(),
    )
}

/// The answer to a permission request whose tool call is `allowed` or
/// not: its option that allows the call once, or that rejects it, once
/// before always; none cancels the call.
pub(super) fn permission(request: &Permission, allowed: bool) -> PermissionAnswer {
    let kinds = match allowed {
        true => &[PermissionKind::AllowOnce][..],
        false => &[PermissionKind::RejectOnce, PermissionKind::RejectAlways][..],
    };
    match kinds.iter().find_map(|&kind| request.option(kind)) {
        Some(option) => PermissionAnswer::Selected(option.to_owned()),
        None => PermissionAnswer::Cancelled,
    }
}

/// Where the approval request a tool call waits for stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decided {
    Waiting,
    /// Approved, which asking for the call again uses up.
    Approved,
    /// Denied, withdrawn or outdated, which rejects the call.
    Refused,
}

/// Where the request `asked` stands, as its number shows `now`: a request
/// that took its number meanwhile is another, which leaves it refused.
pub(super) fn decided(asked: &ApprovalRequest, now: &ApprovalRequest) -> Decided {
    match now.status {
        _ if now.key != asked.key => Decided::Refused,
        DecisionStatus::Pending => Decided::Waiting,
        DecisionStatus::Approved => Decided::Approved,
        DecisionStatus::Denied | DecisionStatus::Outdated | DecisionStatus::Withdrawn => {
            Decided::Refused
        }
    }
}

#[cfg(test)]
mod tests;
