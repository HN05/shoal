//! `shoal internal agent-state`, `turn-failed` and `turn-interrupted`.
use crate::report::Report as Printing;
use std::time::SystemTime;

use anyhow::Result;
use shoal_core::execution::recovery;
use shoal_ids::{agent_session_ids::AgentSessionId, execution_ids::ExecutionId};
use shoal_protocol::{
    executions::FailedTurn, list_status::ListStatus, space_names::SpaceSelector, validate,
};

use crate::{
    agents::{
        hook_reports::{Report, Sending},
        integration,
    },
    ai::IntegrationKind,
    caller::Caller,
    client::agents,
    model::AgentStatus,
    protocol::TurnEnd,
    state::{AgentState, TurnFailure},
    time::UnixTime,
};

/// Report `state` for the agent of the space `space` names, else the one
/// this runs in, which ends a turn of an agent with integration `ends_turn`
/// when one is named, and print the status as `printer` declares it.
pub async fn report_state(
    caller: Caller<'_>,
    printer: &impl Printing<AgentStatus>,
    space: Option<SpaceSelector>,
    (state, ends_turn): (AgentState, Option<IntegrationKind>),
) -> Result<i32> {
    let event = super::input::event();
    let report = Report::State {
        state,
        session: event.as_ref().and_then(session_of),
        turn_end: ends_turn.map(|integration| TurnEnd {
            final_message: event.as_ref().and_then(final_message),
            ..turn_end(caller, integration)
        }),
    };
    print(printer, send_kept(caller, space, report).await?)
}

/// Report the turn that the hook event of an agent with `integration`
/// says an API error ended, which leaves the agent idle, with the reset its
/// error states. An event the integration cannot read reports an unknown
/// failure.
pub async fn report_failure(
    caller: Caller<'_>,
    printer: &impl Printing<AgentStatus>,
    space: Option<SpaceSelector>,
    integration: IntegrationKind,
) -> Result<i32> {
    let event = super::input::event().unwrap_or_default();
    let integration_of = self::integration(integration);
    let report = Report::TurnFailure {
        failure: integration_of
            .turn_failure(&event)
            .unwrap_or(TurnFailure::Other),
        resets_at: integration_of.stated_reset(&event, UnixTime::now()),
        session: session_of(&event),
        turn_end: turn_end(caller, integration),
    };
    print(printer, send_kept(caller, space, report).await?)
}

/// Report the turn of an agent with `integration` that an interrupt ended,
/// such as the user's interrupt key, which leaves the agent idle at its
/// prompt without the hook that ends its other turns.
pub async fn report_interrupt(
    caller: Caller<'_>,
    printer: &impl Printing<AgentStatus>,
    space: Option<SpaceSelector>,
    integration: IntegrationKind,
) -> Result<i32> {
    let event = super::input::event();
    let report = Report::State {
        state: AgentState::Idle,
        session: event.as_ref().and_then(session_of),
        turn_end: Some(TurnEnd {
            interrupted: true,
            ..turn_end(caller, integration)
        }),
    };
    print(printer, send_kept(caller, space, report).await?)
}

/// Send `report` for the agent of the space `space` selects. The report
/// stays on disk while it is sent. A report the daemon does not receive
/// stays for the daemon to find and tell the user about, even when the
/// hook's time limit ends this process first.
async fn send_kept(
    caller: Caller<'_>,
    space: Option<SpaceSelector>,
    report: Report,
) -> Result<AgentStatus> {
    let kept = keep(caller, space.is_none(), &report);
    let made = kept.as_ref().map_or_else(SystemTime::now, Sending::made);
    let sent = send(caller, space, report, made).await;
    if let Some(kept) = kept {
        match &sent {
            Ok(_) => kept.delivered(),
            Err(error) => kept.failed(format!("{error:#}")),
        }
    }
    sent
}

/// `report` kept on disk when the hook of a workspace process's own space,
/// as `own` says, makes it. One that cannot be kept is sent all the same.
fn keep(caller: Caller<'_>, own: bool, report: &Report) -> Option<Sending> {
    let paths = caller.paths;
    let space = crate::env::own_space(caller.env).filter(|_| own && paths.is_scoped())?;
    let execution = (caller.env.nonempty(crate::env::EXECUTION_ID))
        .map(|execution| ExecutionId::from(execution.to_owned()));
    Sending::keep(paths, &space, report.clone(), execution).ok()
}

/// Send `report`, which a hook `made`, for the agent of the space `space`
/// selects.
async fn send(
    caller: Caller<'_>,
    space: Option<SpaceSelector>,
    report: Report,
    made: SystemTime,
) -> Result<AgentStatus> {
    let paths = caller.paths;
    let space = super::own_space(caller, space).await?;
    let made = Some(made);
    match report {
        Report::State {
            state,
            session,
            turn_end,
        } => agents::set_state(paths, space, state, session, turn_end, made).await,
        Report::TurnFailure {
            failure,
            resets_at,
            session,
            turn_end,
        } => {
            let failed = FailedTurn { failure, resets_at };
            agents::report_turn_failure(paths, space, failed, session, turn_end, made).await
        }
    }
}

/// What the hook of an agent with `integration` reports when its turn
/// ends: how long its prompt cache lives, as the environment the hook runs
/// in gives it.
fn turn_end(caller: Caller<'_>, integration: IntegrationKind) -> TurnEnd {
    let paths = caller.paths;
    let variable = |name: &str| caller.env.var_os(name).map(ToOwned::to_owned);
    let lifetime = crate::agents::prompt_cache(integration, &variable, &paths.home);
    TurnEnd {
        prompt_cache_secs: lifetime.map(|lifetime| lifetime.as_secs()),
        final_message: None,
        interrupted: false,
    }
}

fn print(printer: &impl Printing<AgentStatus>, status: AgentStatus) -> Result<i32> {
    let label = ListStatus::agent(status.state).label();
    let message = format!("Agent state: {label}");
    printer.report(&message, status)?;
    Ok(0)
}

/// The final message of the turn a `Stop` hook event ends, as Claude Code
/// and Codex pass it, cut as [`reported_message`] cuts it.
fn final_message(event: &serde_json::Value) -> Option<String> {
    let message = event["last_assistant_message"].as_str()?;
    Some(reported_message(message).to_owned())
}

/// `message` cut just past the longest question the daemon keeps, so the
/// report of the turn it ends stays small and the daemon still sees the
/// cut.
pub(crate) fn reported_message(message: &str) -> &str {
    let mut end = message.len().min(validate::MAX_AGENT_MESSAGE_LEN + 1);
    while !message.is_char_boundary(end) {
        end += 1;
    }
    &message[..end]
}

/// The agent session a hook event names.
fn session_of(event: &serde_json::Value) -> Option<AgentSessionId> {
    event["session_id"]
        .as_str()
        .filter(|session| recovery::valid_session(session))
        .map(|session| session.to_owned().into())
}

#[cfg(test)]
mod tests;
