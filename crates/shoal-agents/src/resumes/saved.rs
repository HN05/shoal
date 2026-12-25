use anyhow::{Context as _, Result, ensure};

use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery::Saved;
use crate::model::{AgentResume, QueueEntry, ResumeOutcome, Space};
use crate::protocol::SavedAgent;
use crate::state::ExecutionState;
use crate::stopped_work::PermissionTargets;
use shoal_daemon_base::callers::Caller;
use shoal_protocol::space_names::SpaceSelector;

impl Agents {
    pub(super) async fn restore_saved(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &Space,
        resume: AgentResume,
    ) -> Result<ResumeOutcome> {
        let mut saved = self.saved(&space.id).await?;
        if !resume.executions.is_empty() {
            saved.retain_restoring(&resume.executions);
        }
        if saved.is_empty() {
            let reason = "no stopped agents or commands for this space".to_owned();
            return Ok(ResumeOutcome::Nothing { reason });
        }
        if saved.agents.is_empty() && saved.sessions.is_empty() {
            let commands = self
                .take_commands(daemon, &space.id, &saved.commands)
                .await?;
            return Ok(ResumeOutcome::Commands { commands });
        }
        self.ensure_restores_start(daemon, space, &saved, &resume)
            .await?;
        self.ensure_stopped(daemon, space, &saved).await?;
        if let Some(change) = &resume.change {
            let agents = saved_agents(space, &saved);
            let targets = PermissionTargets {
                agents: &agents,
                launches: &[],
            };
            (self.change_stopped_permissions(daemon, targets, change, caller)).await?;
        }
        let entries = (self.queue_restores(daemon, space, &saved, resume)).await?;
        let selector = SpaceSelector::id(&space.id);
        (self.record_user_interaction(daemon, caller, &selector)).await;
        let commands = match saved.restores_outside_wrappers() {
            true => Vec::new(),
            false => {
                self.take_commands(daemon, &space.id, &saved.commands)
                    .await?
            }
        };
        Ok(ResumeOutcome::Queued { entries, commands })
    }

    /// A waiting wrapper restores its agent where it stopped, and an agent that
    /// runs detached needs no place.
    async fn ensure_restores_start(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        saved: &Saved,
        resume: &AgentResume,
    ) -> Result<()> {
        if !saved.restores_outside_wrappers() {
            return Ok(());
        }
        let settings = daemon.settings().space_settings(space).await?;
        let detached = |agent: &shoal_protocol::agent::Agent| {
            (crate::agents::agent_integration(&settings, agent).launch()).is_detached()
        };
        if !saved.restores_in_places(detached) {
            return Ok(());
        }
        crate::queued_starts::ensure_background_start(
            &self.operations,
            &settings,
            &resume.env,
            self.config.inherited(),
        )
            .with_context(|| {
                format!(
                    "cannot restore the agents of {} in the background; pass --focus to restore one here",
                    space.name
                )
            })
    }

    /// Clears an execution that a daemon restart or an unproven stop left
    /// unknown once its processes are proven gone. An agent whose wrapper waits
    /// to restore it is stopped, not running.
    async fn ensure_stopped(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        saved: &Saved,
    ) -> Result<()> {
        if space.worktree().is_none() {
            return Ok(());
        }
        let mut executions = self.space_executions(&space.id).await?;
        self.annotate_stops(&mut executions).await;
        for session in saved.agents.iter().chain(&saved.sessions) {
            let Some(execution) = executions.iter().find(|e| e.id == session.id) else {
                continue;
            };
            ensure!(
                !execution.state.connected() || execution.stopped.is_some(),
                "the agent {} of {} is active; stop it before restoring",
                session.id,
                space.name
            );
            if execution.state == ExecutionState::Unknown {
                let ended = daemon
                    .processes()
                    .prove_execution_ended(&space.id, &session.id);
                ensure!(
                    ended.await?,
                    "the agent {} of {} is still unresolved; stop what remains of it with shoal stop, then restore again",
                    session.id,
                    space.name
                );
            }
        }
        Ok(())
    }

    /// A last session holds no heavy slot, so it continues at once when the
    /// resume names its space alone and no stopped agent restores with it.
    async fn queue_restores(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        saved: &Saved,
        resume: AgentResume,
    ) -> Result<Vec<QueueEntry>> {
        let now = resume.now || (resume.alone && saved.agents.is_empty());
        let selector = SpaceSelector::id(&space.id);
        let mut entries = Vec::new();
        for session in saved.agents.iter().chain(&saved.sessions) {
            let (execution, env) = (&session.id, resume.env.clone());
            entries.push(match now {
                true => (self.start_stopped_restore(daemon, &selector, execution, env)).await?,
                false => (self.queue_stopped_restore(daemon, &selector, execution, env)).await?,
            });
        }
        Ok(entries)
    }
}

fn saved_agents(space: &Space, saved: &Saved) -> Vec<SavedAgent> {
    (saved.agents.iter().chain(&saved.sessions))
        .map(|session| SavedAgent {
            workspace: SpaceSelector::id(&space.id),
            execution: session.id.clone(),
        })
        .collect()
}
