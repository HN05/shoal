//! Interrupted turns. The daemon of the machine an agent runs on types its
//! interrupt key into its place, or has the wrapper of an agent that speaks
//! ACP cancel its turn. An interrupt ends the turn without the hook that
//! ends its other turns, so the daemon records that turn's end and whether
//! the agent idles after it.
use anyhow::{Result, ensure};
use shoal_ids::execution_ids::ExecutionId;

use crate::Agents;
use crate::daemon::Daemon;
use crate::model::{AgentStatus, InterruptedTurns, RunningAgent, Space, TurnInterruption};
use crate::refusal::{Reason, Refusal};
use decide::{Current, Interruption, Keystrokes, Turn};
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::space_names::SpaceSelector;

mod decide;

/// The turn an interrupt is for: the turn its agent was in, as the space
/// counts them, and the canonical number of the thread the agent worked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpectedTurn {
    pub thread: ItemNumber,
    pub turn: i64,
}

impl Agents {
    /// The agents connected in the space `selector` names, a workspace's or
    /// a running chat's, with the turns they reported and the places they
    /// run in.
    pub async fn space_agents(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Vec<RunningAgent>> {
        let space = daemon.spaces().space(selector).await?;
        Ok((self.running_agents().await?.into_iter())
            .filter(|agent| agent.space_id == space.id && agent.agent.is_some())
            .collect())
    }

    /// Refuse, naming each, when Shoal cannot interrupt every running turn
    /// of the space `selector` names, without acting.
    pub async fn check_interrupt(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<()> {
        let (_, turns) = self.running_turns(daemon, selector).await?;
        decide::refuse_any(&turns)
    }

    /// Cancel every running turn of the space `selector` names: type each
    /// agent's interrupt key into its place, or have its ACP client cancel
    /// it, then record the interrupt. One that fails does not keep the
    /// others from it. With `expected`, refuse unless the space's agent
    /// still runs that turn for that thread.
    pub async fn interrupt_turns(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        expected: Option<&ExpectedTurn>,
    ) -> Result<InterruptedTurns> {
        let (space, turns) = self.running_turns(daemon, selector).await?;
        if let Some(expected) = expected {
            self.ensure_expected(&space, expected)?;
        }
        let selector = SpaceSelector::id(&space.id);
        let mut interrupted = Vec::new();
        for turn in turns {
            interrupted.push(self.interrupt_one(daemon, &selector, turn).await);
        }
        Ok(InterruptedTurns { turns: interrupted })
    }

    /// Interrupt `turn` as it was decided, or tell why Shoal could not.
    async fn interrupt_one(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        turn: Turn,
    ) -> TurnInterruption {
        let interrupted = match turn.interruption {
            Ok(Interruption::Keys(keys)) => {
                (self.type_interrupt(daemon, selector, turn.execution, &keys)).await
            }
            Ok(Interruption::Cancel) => (self.cancel_turn(daemon, selector, turn.execution)).await,
            Err(refusal) => Err(anyhow::anyhow!(refusal)),
        };
        TurnInterruption {
            agent: turn.agent,
            error: interrupted.err().map(|error| format!("{error:#}")),
        }
    }

    /// The space `selector` names, with how to interrupt each running turn
    /// of its agents.
    async fn running_turns(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<(Space, Vec<Turn>)> {
        let space = daemon.spaces().space(selector).await?;
        let agents = (self.space_agents(daemon, &SpaceSelector::id(&space.id))).await?;
        let settings = daemon.settings().space_settings(&space).await?;
        let turns = decide::running_turns(&space.name, &agents, &settings);
        Ok((space, turns))
    }

    /// Refuse an interrupt for `expected` unless the agent of `space` still
    /// runs that turn for that thread, as one snapshot of the records says.
    fn ensure_expected(&self, space: &Space, expected: &ExpectedTurn) -> Result<()> {
        let state = self.store.state();
        let current = Current {
            state: crate::turn_state::get(&state, &space.id).map(|status| status.state),
            turn: crate::turn_state::turn_of(&state, &space.id).0,
            thread: self.records.threads().current_thread(&state, &space.id),
        };
        decide::ensure_expected(&space.name, expected, &current)
            .map_err(|message| Refusal::new(Reason::NotFound, message).into())
    }

    async fn type_interrupt(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: ExecutionId,
        keys: &Keystrokes,
    ) -> Result<()> {
        // Before the keys, so the agent's read of them is not the user's.
        self.report_typing(daemon, selector, &execution).await?;
        (daemon.terminals())
            .send_keys(&keys.place, &keys.key)
            .await?;
        self.interrupt_turn(daemon, selector, execution).await?;
        Ok(())
    }

    /// Have the wrapper of `execution`, the ACP client of its agent, cancel
    /// the agent's turn, then record the interrupt.
    async fn cancel_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: ExecutionId,
    ) -> Result<()> {
        ensure!(
            self.turn_cancels.cancel(&execution),
            "the wrapper of execution {execution} is not connected"
        );
        self.interrupt_turn(daemon, selector, execution).await?;
        Ok(())
    }

    /// Record that an interrupt ended the turn of the agent `execution`
    /// runs, as [`Self::space_agents`] lists it, in the space `selector`
    /// names.
    pub async fn interrupt_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: ExecutionId,
    ) -> Result<AgentStatus> {
        let space = daemon.spaces().space(selector).await?;
        let runs_here = (self.executions)
            .with_agent(&execution, |agent| agent.workspace_id == space.id)
            .await
            == Some(true);
        ensure!(
            runs_here,
            "no connected agent of {} runs execution {execution}",
            space.name
        );
        (self.end_interrupted_turn(daemon, &SpaceSelector::id(&space.id), Some(execution))).await
    }

    /// Whether the agent of `execution` idles after an interrupt ended its
    /// last turn.
    pub async fn turn_interrupted(&self, execution: &ExecutionId) -> bool {
        crate::turn_state::interrupted(&self.store.state(), execution)
    }
}

#[cfg(test)]
mod tests;
