use anyhow::{Result, ensure};
use shoal_core::config::Effective;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent::Agent;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::sessions::Origin;
use shoal_protocol::space_names::SpaceName;

use super::ExpectedTurn;
use crate::model::RunningAgent;
use crate::state::AgentState;

#[derive(Debug, PartialEq)]
pub(super) struct Turn {
    pub execution: ExecutionId,
    pub agent: Agent,
    pub interruption: Result<Interruption, String>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Interruption {
    Keys(Keystrokes),
    Cancel,
}

#[derive(Debug, PartialEq)]
pub(super) struct Keystrokes {
    pub place: Origin,
    pub key: String,
}

pub(super) fn running_turns(
    space: &SpaceName,
    agents: &[RunningAgent],
    settings: &Effective,
) -> Vec<Turn> {
    (agents.iter())
        .filter(|running| runs_turn(running.state))
        .filter_map(|running| {
            let agent = running.agent.clone()?;
            Some(Turn {
                execution: running.execution.clone(),
                interruption: interruption(space, &agent, running.origin.as_ref(), settings),
                agent,
            })
        })
        .collect()
}

fn runs_turn(state: Option<AgentState>) -> bool {
    matches!(state, Some(AgentState::Working | AgentState::Waiting))
}

fn interruption(
    space: &SpaceName,
    agent: &Agent,
    place: Option<&Origin>,
    settings: &Effective,
) -> Result<Interruption, String> {
    let integration = crate::agents::agent_integration(settings, agent);
    if let crate::agents::Launch::Acp = integration.launch() {
        return Ok(Interruption::Cancel);
    }
    let place = place.ok_or_else(|| {
        format!("{agent} in {space} runs in no terminal session Shoal can type into")
    })?;
    let key = (integration.interrupt_key())
        .ok_or_else(|| format!("Shoal knows no key that interrupts {agent} in {space}"))?;
    Ok(Interruption::Keys(Keystrokes {
        place: place.clone().into_typed(),
        key: key.to_owned(),
    }))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Current {
    pub state: Option<AgentState>,
    pub turn: Option<i64>,
    pub thread: Option<ItemNumber>,
}

pub(super) fn ensure_expected(
    space: &SpaceName,
    expected: &ExpectedTurn,
    current: &Current,
) -> Result<(), String> {
    let same = runs_turn(current.state)
        && current.turn == Some(expected.turn)
        && current.thread == Some(expected.thread);
    if same {
        return Ok(());
    }
    Err(format!(
        "the agent of {space} no longer runs turn {} for that thread, so Shoal left it running",
        expected.turn
    ))
}

pub(super) fn refuse_any(turns: &[Turn]) -> Result<()> {
    let refusals: Vec<&str> = (turns.iter())
        .filter_map(|turn| turn.interruption.as_ref().err())
        .map(String::as_str)
        .collect();
    ensure!(refusals.is_empty(), "{}", refusals.join("; "));
    Ok(())
}

#[cfg(test)]
mod tests;
