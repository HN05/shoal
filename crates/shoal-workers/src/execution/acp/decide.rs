//! What the wrapper does with what an ACP agent's session sends: pure
//! decisions over its messages.
use std::{path::PathBuf, time::Duration};

use shoal_acp::{
    Began, ConfigOption, OptionCategory, Permission, PermissionAnswer, PermissionKind, PlanStep,
    StepStatus, StopReason, TurnError,
};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::{
    agent::ModelChoice,
    approvals::{ApprovalRequest, DecisionStatus},
    progress::{self, ProgressChange, StepState},
    tool_calls::ToolCall,
};

use crate::launch::SessionOrigin;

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

/// The first prompt of a session that `began` so from `origin`. A resumed
/// session already holds its instructions. A new session in place of one
/// the agent could not resume first learns where that session's
/// conversation is, in `previous`.
pub(super) fn opening_prompt(
    (origin, began): (&SessionOrigin, Began),
    (instructions, prompt): (&str, Option<&str>),
    took_instructions: bool,
    previous: impl FnOnce(&AgentSessionId) -> PathBuf,
) -> Option<String> {
    match (origin, began) {
        (_, Began::Resumed) => first_prompt("", prompt, true),
        (SessionOrigin::Resume(session), Began::New) => {
            let note = format!(
                "The agent cannot resume or load sessions, so this new session replaces \
                 session {session}. Its conversation is in {}.",
                previous(session).display()
            );
            let rest = first_prompt(instructions, prompt, took_instructions);
            Some(
                [Some(note), rest]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            )
        }
        _ => first_prompt(instructions, prompt, took_instructions),
    }
}

/// A value the session runs with, which an option of `category` takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Wanted<'a> {
    pub(super) value: &'a str,
    pub(super) category: OptionCategory,
    pub(super) label: &'static str,
}

/// The values a session takes to run with `model`, its model first, since
/// the efforts a session offers can depend on its model.
pub(super) fn wanted_settings(model: &ModelChoice) -> impl Iterator<Item = Wanted<'_>> {
    let wanted = [
        (&model.model, OptionCategory::Model, "model"),
        (&model.effort, OptionCategory::ThoughtLevel, "effort"),
    ];
    (wanted.into_iter()).filter_map(|(value, category, label)| {
        Some(Wanted {
            value: value.as_deref()?,
            category,
            label,
        })
    })
}

/// The option among the session's `options` that takes `wanted`, and the
/// ID of its value, or why the agent cannot take it: no option of its
/// category, or no value of that name.
pub(super) fn option_value(
    options: &[ConfigOption],
    wanted: Wanted<'_>,
) -> Result<(String, String), String> {
    let Wanted {
        value,
        category,
        label,
    } = wanted;
    let option = (options.iter())
        .find(|option| option.category == Some(category))
        .ok_or_else(|| format!("the agent offers no {label} option to set to {value}"))?;
    let chosen = option.value(value).ok_or_else(|| {
        let offered: Vec<&str> = (option.values.iter())
            .map(|value| value.id.as_str())
            .collect();
        format!(
            "the agent offers no {label} {value}; it offers {}",
            offered.join(", ")
        )
    })?;
    Ok((option.id.clone(), chosen.id.clone()))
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
