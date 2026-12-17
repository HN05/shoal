//! Which turns of a space an interrupt takes, and how Shoal interrupts each:
//! pure decisions over the space's agents and settings.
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

/// A running turn, with how to interrupt it or why Shoal cannot.
#[derive(Debug, PartialEq)]
pub(super) struct Turn {
    pub execution: ExecutionId,
    pub agent: Agent,
    pub interruption: Result<Interruption, String>,
}

/// How Shoal interrupts a turn.
#[derive(Debug, PartialEq)]
pub(super) enum Interruption {
    /// Type the agent's interrupt key into its place.
    Keys(Keystrokes),
    /// Have the agent's wrapper, its ACP client, cancel the turn.
    Cancel,
}

/// The key that interrupts an agent's turn, and the place it goes to.
#[derive(Debug, PartialEq)]
pub(super) struct Keystrokes {
    /// The place the agent runs in, or the session nested there.
    pub place: Origin,
    pub key: String,
}

/// The turns of `agents`, those of the space `space`, that run, each with
/// how its integration under `settings` takes an interrupt. An agent whose
/// turn Shoal has not heard of since a daemon restart runs none.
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

/// A turn waits for the user while it asks a question or for permission.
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

/// What the records say the agent of a space works on now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Current {
    pub state: Option<AgentState>,
    /// The turn the agent is in, as its space counts them.
    pub turn: Option<i64>,
    /// The canonical number of the thread the agent works for.
    pub thread: Option<ItemNumber>,
}

/// Refuse an interrupt for `expected` unless the agent of the space
/// `space`, which works on `current`, still runs that turn for that thread.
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

/// Refuse, naming each, when Shoal cannot interrupt one of `turns`.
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
