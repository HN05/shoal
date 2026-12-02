//! The worktree of a chat that becomes a workspace. See
//! `docs/design/spaces.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, bail};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use crate::git::existing_branch::BranchExt;
use crate::lifecycle::worktree::Registration;
use crate::state::WorkspaceState;
use crate::workspace::lifecycle::{self, Hold};
use crate::workspace::{NewWorkspace, branches::OpenTarget, creation::WorkspaceSource};
use crate::{
    conversions::{
        Conversion, Converting, Pending,
        decide::{Effect, Event},
    },
    git::{
        self,
        worktree::{BranchRemoval, FileRemoval},
    },
    model::{Repository, Workspace},
    protocol::CreationOptions,
};
use shoal_store::lifecycle::Reservation;

impl Spaces {
    /// Uses the local or remote branch of that name, or else a new one from
    /// `base` or the default branch. The workspace replaces the chat's
    /// record before its worktree is made. A worktree that fails gives the
    /// chat back.
    pub async fn create_converted_workspace(
        &self,
        daemon: &dyn Daemon,
        converting: Converting,
        branch: String,
        base: Option<String>,
        options: CreationOptions,
    ) -> Result<Workspace> {
        let Some(repository) = converting.chat.repository_id.clone() else {
            bail!("a chat without a repository cannot become a workspace");
        };
        // Held until the worktree is checked or the chat given back, so no
        // relocation hands the chat's agent over to a workspace that goes.
        let handovers = &self.conversion_handovers;
        (handovers
            .hold(self.create_converted(daemon, converting, repository, branch, base, options)))
        .await
    }

    /// Call once the hand-overs are held.
    async fn create_converted(
        &self,
        daemon: &dyn Daemon,
        converting: Converting,
        repository: shoal_ids::repository_ids::RepositoryId,
        branch: String,
        base: Option<String>,
        options: CreationOptions,
    ) -> Result<Workspace> {
        let (repo, git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(repository))
            .await?;
        git::check_branch_name(&branch)?;
        let source = self.converted_source(daemon, &repo, &branch, base).await?;
        // An existing branch goes under its local name, without its remote.
        // A new one takes the name every new branch is allocated, its
        // directory named after the branch asked for.
        let (name, branch) = match &source {
            WorkspaceSource::Existing { branch, .. } => {
                (branch.name.to_string(), branch.name.clone())
            }
            WorkspaceSource::New { .. } => {
                (branch.clone(), self.available_branch(&repo, &branch).await?)
            }
        };
        let chat = converting.chat.id.clone();
        // A disposable chat becomes a disposable workspace, which takes only
        // a new branch.
        let options = CreationOptions {
            disposable: converting.chat.disposable,
            ..options
        };
        let new = NewWorkspace {
            options,
            converts: Some(Box::new(converting)),
            ..Default::default()
        };
        let created =
            (self.create_branch_workspace(daemon, &repo, name, branch, source, new, git)).await;
        if created.is_err() {
            self.undo_failed_worktree(daemon, &chat).await;
        }
        created
    }

    /// An existing branch must not be any workspace's.
    async fn converted_source(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        branch: &str,
        base: Option<String>,
    ) -> Result<WorkspaceSource> {
        if !self.branch_exists(repo, branch).await? {
            return Ok(WorkspaceSource::New { base, parent: None });
        }
        match self
            .open_target(daemon, repo, branch, Default::default())
            .await?
        {
            OpenTarget::Create(branch) => Ok(WorkspaceSource::Existing {
                branch,
                base,
                restores: None,
            }),
            OpenTarget::Reopen(workspace) => {
                bail!(
                    "branch {branch} is the branch of workspace {}",
                    workspace.name
                )
            }
        }
    }

    /// Finds branches as opening an existing branch does: by name, or with
    /// the remote, such as `origin/topic`. Without the remotes, as offline,
    /// only the local and fetched ones count.
    async fn branch_exists(&self, repo: &Repository, branch: &str) -> Result<bool> {
        let names = match git::existing_branch::list(&repo.path).await {
            Ok(branches) => (branches.iter())
                .flat_map(|existing| {
                    let remote = (existing.remote.as_ref())
                        .map(|remote| format!("{remote}/{}", existing.name));
                    [
                        Some(existing.name.to_string()),
                        remote,
                        Some(existing.selector()),
                    ]
                })
                .flatten()
                .collect(),
            Err(error) => {
                crate::log!(
                    "remote branches of {} not listed: {error:#}",
                    repo.path.display()
                );
                let mut names: Vec<String> = (git::branch::names_in_use(&repo.path).await?)
                    .into_iter()
                    .map(String::from)
                    .collect();
                if git::remote_branch(&repo.path, branch).await?.is_some() {
                    names.push(branch.to_owned());
                }
                names
            }
        };
        Ok(names.iter().any(|name| name == branch))
    }

    /// Gives the chat back once its workspace's worktree failed, recording
    /// that step first. A failure is logged, and the next relocation pass
    /// tries again.
    async fn undo_failed_worktree(&self, daemon: &dyn Daemon, chat: &SpaceId) {
        let begun = self.begin_step(chat, Event::WorktreeFailed, Effect::GiveChatBack);
        let undone = match begun.await {
            Ok(Some((claim, conversion))) => {
                let undone = self.give_chat_back(daemon, chat, &conversion).await;
                drop(claim);
                undone
            }
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        if let Err(error) = undone {
            crate::log!("chat {chat} not given back: {error:#}");
        }
    }

    /// Takes down what the workspace made, then gives the chat its row
    /// back, which ends `conversion`. The workspace stays held as being
    /// removed throughout, so no setup or command starts there. When a step
    /// fails, the workspace returns to its state with what it still owns,
    /// and the conversion stays undoing. Call with the hand-overs held and
    /// the conversion's undo step claimed.
    pub(in crate::conversions) async fn give_chat_back(
        &self,
        daemon: &dyn Daemon,
        chat: &SpaceId,
        conversion: &Conversion,
    ) -> Result<()> {
        let Pending::Workspace(to) = &conversion.pending else {
            return Ok(());
        };
        let held = self.hold_given_back(chat, &to.execution).await?;
        if let Some(reservation) = held {
            let workspace = self.workspace_by_id(chat).await?;
            if let Err(error) = self.take_down_converted(daemon, &workspace).await {
                self.release_lifecycle(reservation, None).await?;
                return Err(error);
            }
            // Giving the chat back deletes the workspace, and its hold
            // with it.
            drop(reservation);
        }
        let (id, records, row) = (chat.clone(), self.records.clone(), to.chat.clone());
        self.store
            .write(move |tx| crate::conversions::record::restore_chat(tx, &*records, &id, &row))
            .await?;
        self.signals.agent_changed();
        Ok(())
    }

    /// Holds the workspace of the space `id` as being removed, refusing
    /// while it records an execution besides the chat's agent, which runs
    /// as `agent`, such as a setup whose processes a cancel did not prove
    /// stopped: giving the chat back forgets those records. None once the
    /// workspace went.
    async fn hold_given_back(
        &self,
        id: &SpaceId,
        agent: &ExecutionId,
    ) -> Result<Option<Reservation>> {
        let (id, agent) = (id.clone(), agent.clone());
        self.store
            .write(move |tx| {
                let others: Vec<String> = (crate::store::executions(tx, &id)?.into_iter())
                    .filter(|execution| execution.id != agent)
                    .map(|execution| execution.id.to_string())
                    .collect();
                anyhow::ensure!(
                    others.is_empty(),
                    "executions of the workspace still run: {}; the chat is given back once they end",
                    others.join(", ")
                );
                let setting_up = [WorkspaceState::Preparing, WorkspaceState::Failed];
                match lifecycle::hold(tx, &id, &setting_up, WorkspaceState::Removing)? {
                    Hold::Held(reservation) => Ok(Some(reservation)),
                    Hold::Gone => Ok(None),
                    Hold::Stale(state) => {
                        bail!("the workspace is {state}; its chat is given back once it ends that")
                    }
                }
            })
            .await
    }

    /// Takes the workspace down as a removal does, since giving the chat
    /// back deletes the records of what it owns: its pre-remove hook, whose
    /// failure keeps it, and its resource permits' release hooks, then its
    /// containers, simulators and worktree through the removal's own step,
    /// then its post-remove hook. Only its setup ran there, which has ended.
    async fn take_down_converted(&self, daemon: &dyn Daemon, workspace: &Workspace) -> Result<()> {
        let post_remove = self.prepare_post_remove_hook(daemon, workspace).await?;
        if workspace.path.exists() {
            self.run_pre_remove_hook(daemon, workspace).await?;
        }
        self.run_resource_release_hooks(daemon, workspace).await?;
        self.remove_converted_worktree(daemon, workspace).await?;
        if let Some(hook) = post_remove {
            self.post_remove(daemon, workspace, &hook).await;
        }
        Ok(())
    }

    /// Its containers, simulators and worktree, through the removal's own
    /// step.
    async fn remove_converted_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<()> {
        let selector = crate::repository::Selector::from(workspace.repository().clone());
        let (repo, _git) = daemon.repositories().lock_repository(selector).await?;
        let registration = self.converted_registration(daemon, &repo, workspace);
        let registration = registration.await?;
        let (files, branch) = (FileRemoval::Force, BranchRemoval::Keep);
        (self.remove_worktree(daemon, &repo.path, workspace, files, branch, registration))
            .await
            .with_context(|| format!("worktree of {} not removed", workspace.name))
            .map(drop)
    }

    /// How Git holds the worktree, as a removal reads it: gone, disowned
    /// with what an earlier attempt left, or listed once proven the
    /// workspace's, with its directory's identity recorded so a deletion
    /// that stops partway can be finished.
    async fn converted_registration(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
    ) -> Result<Registration> {
        if !workspace.path.exists() {
            return Ok(Registration::Unlisted);
        }
        if self.disowned(workspace, &repo.path).await? {
            return Ok(Registration::Disowned);
        }
        (self.prove_own_worktree(daemon, workspace).await)
            .with_context(|| format!("worktree of {} kept", workspace.name))?;
        self.existing_registration(workspace, &repo.path).await
    }

    /// It must be registered with the repository and have the identity the
    /// workspace recorded.
    async fn prove_own_worktree(&self, daemon: &dyn Daemon, workspace: &Workspace) -> Result<()> {
        anyhow::ensure!(
            self.is_registered_worktree(daemon, workspace).await?,
            "{} is not a worktree of the repository",
            workspace.path.display()
        );
        let current = self.workspace_by_id(&workspace.id).await?;
        self.verify_worktree(daemon, &current).await
    }
}

#[cfg(test)]
mod tests;
