//! Which turns of a space an interrupt takes, and how Shoal interrupts each:
//! pure decisions over the space's agents and settings.
use anyhow::{Result, ensure};
use shoal_core::config::Effective;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent::Agent;
use shoal_protocol::sessions::Origin;
use shoal_protocol::space_names::SpaceName;

use crate::model::RunningAgent;
use crate::state::AgentState;

/// A running turn, with how to interrupt it or why Shoal cannot.
#[derive(Debug, PartialEq)]
pub(super) struct Turn {
    pub execution: ExecutionId,
    pub agent: Agent,
    pub keys: Result<Keystrokes, String>,
}

/// The key that interrupts an agent's turn, and the place it goes to.
#[derive(Debug, PartialEq)]
pub(super) struct Keystrokes {
    /// The place the agent runs in, or the session nested there.
    pub place: Origin,
    pub key: String,
}

/// The turns of `agents`, those of the space `space`, that run, each with
/// the key its integration under `settings` reads as an interrupt. An agent
/// whose turn Shoal has not heard of since a daemon restart runs none.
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
                keys: keystrokes(space, &agent, running.origin.as_ref(), settings),
                agent,
            })
        })
        .collect()
}

/// A turn waits for the user while it asks a question or for permission.
fn runs_turn(state: Option<AgentState>) -> bool {
    matches!(state, Some(AgentState::Working | AgentState::Waiting))
}

fn keystrokes(
    space: &SpaceName,
    agent: &Agent,
    place: Option<&Origin>,
    settings: &Effective,
) -> Result<Keystrokes, String> {
    let place = place.ok_or_else(|| {
        format!("{agent} in {space} runs in no terminal session Shoal can type into")
    })?;
    let key = (crate::agents::agent_integration(settings, agent).interrupt_key())
        .ok_or_else(|| format!("Shoal knows no key that interrupts {agent} in {space}"))?;
    Ok(Keystrokes {
        place: place.clone().into_typed(),
        key: key.to_owned(),
    })
}

/// Refuse, naming each, when Shoal cannot interrupt one of `turns`.
pub(super) fn refuse_any(turns: &[Turn]) -> Result<()> {
    let refusals: Vec<&str> = (turns.iter())
        .filter_map(|turn| turn.keys.as_ref().err())
        .map(String::as_str)
        .collect();
    ensure!(refusals.is_empty(), "{}", refusals.join("; "));
    Ok(())
}

#[cfg(test)]
mod tests;
