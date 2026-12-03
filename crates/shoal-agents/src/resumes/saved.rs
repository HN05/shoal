//! Restoring what a stop saved of a space: its stopped agents, its last
//! sessions and its stopped commands.
use anyhow::{Context as _, Result, ensure};

use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery::{self, Saved, SavedCommand};
use crate::model::{AgentResume, QueueEntry, ResumeOutcome, Space};
use crate::protocol::SavedAgent;
use crate::state::ExecutionState;
use crate::stopped_work::PermissionTargets;
use shoal_daemon_base::callers::Caller;
use shoal_protocol::space_names::SpaceSelector;

impl Agents {
    /// Restore what `space` saved, only what restoring `resume`'s
    /// executions takes when it names any, for `caller`, once nothing
    /// refuses any of it.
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
            let reason = format!("no stopped agents or commands for this {}", space.kind());
            return Ok(ResumeOutcome::Nothing { reason });
        }
        if saved.agents.is_empty() && saved.sessions.is_empty() {
            let commands = take_commands(&mut saved.commands)?;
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
        let entries = self.queue_restores(daemon, space, &saved, resume).await?;
        let selector = SpaceSelector::id(&space.id);
        // A resume the user makes is their interaction with its agent.
        (self.record_user_interaction(daemon, caller, &selector)).await;
        let commands = match saved.restores_outside_wrappers() {
            true => Vec::new(),
            false => take_commands(&mut saved.commands)?,
        };
        Ok(ResumeOutcome::Queued { entries, commands })
    }

    /// Refuse the restores of `saved` that the daemon would start from the
    /// background when no host can take them there from the caller's place
    /// `resume` records; a waiting wrapper restores its agent where it
    /// stopped.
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

    /// Refuse to restore an agent of `saved` whose execution still runs in
    /// `space`, and clear one a daemon restart or an unproven stop left
    /// unknown once its processes are proven gone; an agent whose wrapper
    /// waits to restore it is stopped, not running. A chat's agent registers
    /// only while none of it runs.
    async fn ensure_stopped(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        saved: &Saved,
    ) -> Result<()> {
        if space.worktree().is_none() {
            return Ok(());
        }
        let executions = self.space_executions(&space.id).await?;
        for session in saved.agents.iter().chain(&saved.sessions) {
            let Some(execution) = executions.iter().find(|e| e.id == session.id) else {
                continue;
            };
            ensure!(
                execution.state != ExecutionState::Running || execution.stopped.is_some(),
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

    /// Queue the restore of each agent and last session `saved` keeps of
    /// `space`, starting it at once when `resume` asks for it; a last
    /// session, which holds no heavy slot, continues at once when the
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

/// The agents and last sessions `saved` keeps of `space`, as a change to
/// the permissions they were given names them.
fn saved_agents(space: &Space, saved: &Saved) -> Vec<SavedAgent> {
    (saved.agents.iter().chain(&saved.sessions))
        .map(|session| SavedAgent {
            workspace: SpaceSelector::id(&space.id),
            execution: session.id.clone(),
        })
        .collect()
}

/// Take the stopped `commands` that no other restore holds, which go to the
/// user rather than to a restored agent, each as its arguments.
fn take_commands(commands: &mut Vec<SavedCommand>) -> Result<Vec<Vec<String>>> {
    let mut taken = Vec::new();
    for command in commands.drain(..) {
        // Another restore holding the command reports it.
        let Ok(_claim) = recovery::claim(&command.path) else {
            continue;
        };
        recovery::consume(&command.path)?;
        taken.push(command.argv);
    }
    Ok(taken)
}
