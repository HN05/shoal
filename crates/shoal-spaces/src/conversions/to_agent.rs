use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, ensure};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use super::handoff::Taking;
use crate::{
    agent::Agent,
    config::{Effective, modes::ModeName, permissions::PermissionsConfig},
    model::Space,
    protocol::{AgentChange, AgentSwitch, operations::QueuedLaunch},
    scope::Caller,
};
use shoal_protocol::space_names::SpaceSelector;

impl Spaces {
    pub async fn convert_agent(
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
        let to = (change.agent.clone())
            .context("name the agent tool that takes the work over")?
            .normalized();
        let from = self.agent_of(&space.id).await?;
        ensure!(
            from.as_ref() != Some(&to),
            "the agent of {} is {to} already",
            space.name
        );
        let mode = mode.or(space.mode.clone());
        let mode = mode.unwrap_or_else(|| default_mode(&space));
        let settings = (daemon
            .settings()
            .space_settings_with_templates(&space, None))
        .await?;
        let taking = taking(
            space.narrowing,
            (&settings, self.config.inherited()),
            to.clone(),
            mode,
            change,
        )?;
        self.ensure_taking_held(daemon, &space.id, &taking, caller)
            .await?;
        let at_once = self.switch_agent(daemon, &space, taking).await?;
        Ok(AgentSwitch {
            space,
            from,
            to,
            at_once,
        })
    }

    pub(super) async fn ensure_taking_held(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        taking: &Taking,
        caller: &Caller,
    ) -> Result<()> {
        let selector = SpaceSelector::id(id);
        (daemon.coordination().ensure_agent_held(
            daemon.coordination_daemon(),
            caller,
            &selector,
            &taking.mode,
            &taking.narrowing,
        ))
        .await
    }

    /// The hand-overs are held throughout, so the relocation, which takes a
    /// recorded switch over from the end of a turn, never runs it too.
    pub(super) async fn switch_agent(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        taking: Taking,
    ) -> Result<bool> {
        let handovers = &self.conversion_handovers;
        handovers
            .hold(self.switch_held(daemon, space, taking))
            .await
    }

    /// Call once the hand-overs are held. The switch of a stopped or asleep
    /// agent is recorded first, under the space's admission claim, so no agent
    /// starts there while its sessions are copied.
    async fn switch_held(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        taking: Taking,
    ) -> Result<bool> {
        let id = space.id.clone();
        let admissions = self.claims.agent_admission(&id).await?;
        if let Some(execution) = self.running_agent(daemon, &id).await? {
            let follow_ups = (self.store)
                .write(move |tx| super::pending::record_agent_switch(tx, &id, execution, taking))
                .await?;
            drop(admissions);
            self.follow_up(daemon, follow_ups).await?;
            return Ok(false);
        }
        daemon.agents().ensure_replaceable(space).await?;
        let saved = crate::spaces::sessions::newest_saved(&self.saved_entries(&id).await?);
        let execution = (saved.map(|saved| saved.execution)).unwrap_or_else(ExecutionId::generate);
        let (space, recorded, switching) = (id.clone(), execution.clone(), taking.clone());
        (self.store)
            .write(move |tx| super::pending::record_stopped_switch(tx, &space, recorded, switching))
            .await?;
        drop(admissions);
        // An attach follows the agent across the switch until its restore
        // runs.
        let _moving = self.relocating.mark(&id);
        let switched = async {
            (self.switch_after_turn(daemon, &id, &execution, taking)).await?;
            self.restart_handed_over(daemon, &id).await
        }
        .await;
        if switched.is_err() {
            let space = id.clone();
            (self.store)
                .write(move |tx| super::pending::forget(tx, &space))
                .await?;
        }
        switched.map(|()| true)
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
        note: change.note,
        resumes: None,
    })
}

pub(crate) fn default_mode(space: &Space) -> ModeName {
    match space.worktree() {
        Some(_) => ModeName::DEFAULT,
        None => crate::model::chat_mode(),
    }
}
