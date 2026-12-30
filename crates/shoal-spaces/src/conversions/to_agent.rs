use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, anyhow, ensure};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use super::handoff::{Continues, Taking};
use crate::{
    agent::Agent,
    config::{Effective, modes::ModeName, permissions::PermissionsConfig},
    model::Space,
    protocol::{AgentChange, AgentSwitch, operations::QueuedLaunch},
    scope::Caller,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::operations::OperationId;

impl Spaces {
    /// Restarts the agent of the space in another mode, hands its work to
    /// another agent tool, or both, without touching its worktree.
    pub async fn convert(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        mode: Option<ModeName>,
        change: AgentChange,
        caller: &Caller,
    ) -> Result<AgentSwitch> {
        let space = self.space(selector).await?;
        self.ensure_not_converting(&space.id, &space.name).await?;
        ensure!(
            !self.space_removals.reserved(&space.id),
            "{} is being removed",
            space.name
        );
        let from = self.agent_of(&space.id).await?;
        let current = (space.mode.clone()).unwrap_or_else(|| default_mode(&space));
        let given = (change.agent.clone().map(|agent| agent.normalized()), mode);
        let Target {
            agent: to,
            mode,
            continues,
        } = target(&space.name, (from.as_ref(), current), given)?;
        let settings = (daemon
            .settings()
            .space_settings_with_templates(&space, None))
        .await?;
        // `shoal convert` reads any word that selects no space as a mode.
        crate::config::modes::get(&settings.modes, &mode).map_err(|unknown| {
            anyhow!("{unknown}; to name a space, give its number, its ID or an issue or PR URL")
        })?;
        let taking = Taking {
            continues,
            ..taking(
                space.narrowing,
                (&settings, self.config.inherited()),
                to.clone(),
                mode.clone(),
                change,
            )?
        };
        (self.ensure_taking_held(daemon, &space, &taking, caller)).await?;
        let switching = self.switch_agent(daemon, &space, taking).await?;
        Ok(AgentSwitch {
            space,
            from,
            to,
            mode,
            operation: switching.operation.into(),
            after_turn: switching.after_turn,
        })
    }

    /// Refuses a caller who holds less than the space would have: neither a
    /// `--permission` nor the mode gives it more than its caller has.
    async fn ensure_taking_held(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        taking: &Taking,
        caller: &Caller,
    ) -> Result<()> {
        let (coordination, on) = (daemon.coordination(), daemon.coordination_daemon());
        let selector = SpaceSelector::id(&space.id);
        let agent = (&taking.mode, &taking.narrowing);
        (coordination.ensure_agent_held(on, caller, &selector, agent.0, agent.1)).await?;
        (coordination.ensure_conversion_held(on, caller, space, agent)).await
    }

    /// Records the switch, which the relocation carries out once the running
    /// agent's turn ends, or at once for a stopped or asleep one. Under the
    /// space's admission claim, so no agent starts there before its sessions
    /// are copied.
    pub(super) async fn switch_agent(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        taking: Taking,
    ) -> Result<Switching> {
        let id = space.id.clone();
        let admissions = self.claims.agent_admission(&id).await?;
        let running = self.running_agent(daemon, &id).await?;
        let after_turn = running.is_some();
        let (operation, follow_ups) = match running {
            Some(execution) => {
                (self.store)
                    .write(move |tx| {
                        super::pending::record_agent_switch(tx, &id, execution, taking)
                    })
                    .await?
            }
            None => {
                daemon.agents().ensure_replaceable(space).await?;
                let saved = crate::spaces::sessions::newest_saved(&self.saved_entries(&id).await?);
                let execution =
                    (saved.map(|saved| saved.execution)).unwrap_or_else(ExecutionId::generate);
                (self.store)
                    .write(move |tx| {
                        super::pending::record_stopped_switch(tx, &id, execution, taking)
                    })
                    .await?
            }
        };
        drop(admissions);
        self.follow_up(daemon, follow_ups).await?;
        Ok(Switching {
            operation,
            after_turn,
        })
    }

    pub(crate) async fn running_agent(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<ExecutionId>> {
        Ok((daemon.executions().running_agents().await?.into_iter())
            .find(|agent| agent.space_id == *id && agent.agent.is_some())
            .map(|agent| agent.execution))
    }
}

/// A recorded switch of a space's agent.
pub(super) struct Switching {
    operation: OperationId,
    /// It waits for the turn of the running agent to end.
    after_turn: bool,
}

/// What a conversion makes of a space's agent.
#[derive(Debug, PartialEq, Eq)]
struct Target {
    agent: Agent,
    mode: ModeName,
    continues: Option<Continues>,
}

/// The agent and mode a space of agent `from` in mode `current` converts to
/// when asked for `agent` and `mode`. The same agent goes on from its session;
/// another one takes the work over in a new session.
fn target(
    name: &str,
    (from, current): (Option<&Agent>, ModeName),
    (agent, mode): (Option<Agent>, Option<ModeName>),
) -> Result<Target> {
    let agent = (agent.or(from.cloned())).with_context(|| {
        format!("{name} has no agent to restart; name the tool that starts there with --agent")
    })?;
    let mode = mode.unwrap_or_else(|| current.clone());
    let continues = match from == Some(&agent) {
        true => {
            ensure!(
                mode != current,
                "the agent of {name} is {agent} in the {current} mode already"
            );
            Some(Continues::Leaves(current))
        }
        false => None,
    };
    Ok(Target {
        agent,
        mode,
        continues,
    })
}

pub(super) fn taking(
    narrowing: PermissionsConfig,
    (settings, inherited): (&Effective, &shoal_core::env::Environment),
    agent: Agent,
    mode: ModeName,
    change: AgentChange,
) -> Result<Taking> {
    crate::config::modes::ensure_startable_in(&settings.modes, &mode)?;
    let mut launch = QueuedLaunch::new(agent.clone());
    launch.mode = Some(mode.clone());
    launch.model = change.model.clone();
    let launcher = crate::terminal::launcher_program(settings, inherited);
    crate::agents::check_queued_launch(&launch, (settings, launcher))?;
    Ok(Taking {
        agent,
        mode,
        model: change.model,
        narrowing: change.permissions.applied_to(narrowing),
        narrowed_from: Some(narrowing),
        note: change.note,
        continues: None,
    })
}

pub(crate) fn default_mode(space: &Space) -> ModeName {
    match space.worktree() {
        Some(_) => ModeName::DEFAULT,
        None => crate::model::chat_mode(),
    }
}

#[cfg(test)]
mod tests;
