//! Removing the worktree a space's agent works in for every space: the
//! space becomes a chat once its agent's turn ends, and the agent restarts
//! in the repository's checkout.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, bail, ensure};

use super::pending::ConvertedChat;
use crate::lifecycle::Chat;
use crate::{
    config::modes::ModeName,
    model::{CheckpointCause, Workspace},
    removal::InspectionPolicy,
    target_checks,
};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::removal::WorktreeGoes;
use shoal_protocol::space_names::SpaceSelector;

impl Spaces {
    /// Removes the worktree the agent of `worker` works in for every space,
    /// once a checkpoint keeps its unsaved files. A running agent carries
    /// on in the repository's checkout once its turn ends, when the
    /// worktree goes. A stopped agent's space becomes a stopped chat there,
    /// and a space whose agent never ran a chat without one.
    pub async fn remove_worked_worktree(
        &self,
        daemon: &dyn Daemon,
        worker: &SpaceId,
    ) -> Result<WorktreeGoes> {
        let selector = SpaceSelector::id(worker);
        let workspace = self.convertible_workspace(daemon, &selector).await?;
        let worktree = &workspace.repository.worktree.id;
        crate::holds::ensure_no_user_held_holder(&self.store.state(), worktree)?;
        let mode = crate::model::chat_mode();
        // The chat runs in the checkout, under its settings, not the
        // worktree's.
        let settings = (daemon
            .settings()
            .repository_settings_with_templates(workspace.repository_id()))
        .await?;
        crate::config::modes::ensure_startable_in(&settings.modes, &mode)?;
        let admissions = self.claims.agent_admission(&workspace.id).await?;
        let id = workspace.id.clone();
        let running = self.running_agent(daemon, &id).await?;
        if running.is_none() {
            // Not one that waits in the agent queue, which would start in the
            // worktree after it goes.
            let space = crate::model::Space::from(workspace.clone());
            daemon.agents().ensure_replaceable(&space).await?;
        }
        let (chat, goes) = match running {
            Some(execution) => {
                let chat = self.converted_chat(&id, mode, execution).await?;
                (chat, WorktreeGoes::AfterTurn)
            }
            None => match self.stopped_chat(&workspace, mode.clone()).await? {
                Some(chat) => (chat, WorktreeGoes::Shortly),
                None => {
                    drop(admissions);
                    let chat = Chat {
                        mode: &mode,
                        narrowing: workspace.narrowing,
                        restart: None,
                    };
                    self.remove_worktree_of_agentless(daemon, &id, chat).await?;
                    return Ok(WorktreeGoes::Now);
                }
            },
        };
        let held = goes == WorktreeGoes::Shortly;
        let follow_ups = (self.store)
            .write(move |tx| super::pending::record_chat_conversion(tx, &id, chat, held))
            .await?;
        self.follow_up(daemon, follow_ups).await?;
        Ok(goes)
    }

    /// The chat the stopped agent `workspace` saved last carries on in,
    /// stopped. None when no agent ran there.
    async fn stopped_chat(
        &self,
        workspace: &Workspace,
        mode: ModeName,
    ) -> Result<Option<ConvertedChat>> {
        let saved = self.saved_entries(&workspace.id).await?;
        let newest = crate::spaces::sessions::newest_saved(&saved);
        Ok(newest.map(|saved| ConvertedChat {
            agent: saved.agent,
            execution: saved.execution,
            origin: saved.origin,
            mode,
            narrowing: workspace.narrowing,
        }))
    }

    /// Refuses while the space converts: a workspace that becomes a chat,
    /// whose agent carries on there; a chat that became it, whose agent's
    /// turn end, which another agent's reports would hide, moves it there;
    /// or a space whose work goes over to another agent tool. Takes the
    /// agent a conversion restarts once it was handed over, whose restore
    /// may start before the conversion ends. The caller claims the space's
    /// agent admission.
    pub async fn ensure_takes_agents(&self, selector: &SpaceSelector) -> Result<()> {
        let space = self.space(selector).await?;
        let id = space.id.clone();
        let conversion = (self.store)
            .read(move |db| super::pending::conversion(db.state(), &id))
            .await?;
        let pending = (conversion.filter(|conversion| !conversion.step.restarts()))
            .map(|conversion| conversion.pending);
        let name = &space.name;
        match pending {
            Some(super::Pending::Chat(_)) => bail!(
                "workspace {name} becomes a chat once its agent's turn ends; restore the agent in the chat then"
            ),
            Some(super::Pending::Workspace(_)) => bail!(
                "the agent of the chat that became workspace {name} moves there once its turn ends; start another agent there then"
            ),
            Some(super::Pending::Agent(super::pending::ToAgent { taking, .. })) => bail!(
                "the work of space {name} goes over to {}; start another agent there once it has",
                taking.agent
            ),
            None => Ok(()),
        }
    }

    /// Its agent runs as `execution`.
    async fn converted_chat(
        &self,
        id: &SpaceId,
        mode: ModeName,
        execution: ExecutionId,
    ) -> Result<ConvertedChat> {
        let recorded = self
            .workspace_executions(id)
            .await?
            .into_iter()
            .find(|recorded| recorded.id == execution)
            .context("the agent to carry on is gone")?;
        let agent = recorded
            .agent
            .context("the execution to carry on runs no agent")?;
        Ok(ConvertedChat {
            agent,
            origin: recorded.origin,
            mode,
            narrowing: recorded.narrowing,
            execution,
        })
    }

    /// Refuses a chat, and a workspace that cannot become one now: one the
    /// user holds, another builds on, or whose unsaved files no checkpoint
    /// can keep.
    async fn convertible_workspace(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Workspace> {
        let workspace = self.workspace(selector).await?;
        target_checks::Conversion::Chat
            .judge(&workspace.clone().into())
            .require()?;
        let selector = SpaceSelector::id(&workspace.id);
        let inspection = (self.check_removal(daemon, &selector, InspectionPolicy::GitOnly)).await?;
        ensure!(
            !inspection.check.dirty
                || (self.checkpoint_keeps_unsaved_files(
                    daemon,
                    &workspace,
                    CheckpointCause::Removal
                ))
                .await?,
            "a checkpoint cannot keep the unsaved files of {}; commit or delete them first",
            workspace.name
        );
        Ok(workspace)
    }
}

#[cfg(test)]
mod tests;
