use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, bail};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use crate::conversions::decide::GiveBack;
use crate::git::existing_branch::BranchExt;
use crate::lifecycle::worktree::Registration;
use crate::protocol::CommitStart;
use crate::state::WorkspaceState;
use crate::workspace::added::AddedHead;
use crate::workspace::lifecycle::{self, Hold};
use crate::workspace::{NewWorkspace, branches::OpenTarget, creation::WorkspaceSource, outputs};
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
    /// The workspace replaces the chat's record before its worktree is made. A
    /// worktree that fails gives the chat back.
    pub async fn create_converted_workspace(
        &self,
        daemon: &dyn Daemon,
        converting: Converting,
        branch: String,
        base: Option<String>,
        options: CreationOptions,
    ) -> Result<Workspace> {
        let head = AddedHead::Branch { branch, base };
        (self.create_converted(daemon, converting, head, (None, None), options)).await
    }

    pub(super) async fn create_converted(
        &self,
        daemon: &dyn Daemon,
        converting: Converting,
        head: AddedHead,
        (path, git_profile): (Option<std::path::PathBuf>, Option<&str>),
        options: CreationOptions,
    ) -> Result<Workspace> {
        let Some(repository) = converting.chat.repository_id().cloned() else {
            bail!("a space without a repository cannot get a worktree");
        };
        let (repo, git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(repository))
            .await?;
        let chat = converting.chat.id.clone();
        // A disposable chat becomes a disposable workspace, which takes only
        // a new branch.
        let options = CreationOptions {
            labels: converting.chat.labels.clone(),
            disposable: converting.chat.disposable,
            ..options
        };
        let outputs = outputs::of_mode(daemon, &repo.id, &converting.mode).await?;
        let new = NewWorkspace {
            options,
            path,
            git_profile,
            converts: Some(Box::new(converting)),
            outputs,
            ..Default::default()
        };
        let created = match head {
            AddedHead::Branch { branch, base } => {
                let (name, branch, source) =
                    (self.converted_branch(daemon, &repo, branch, base)).await?;
                (self.create_branch_workspace(daemon, &repo, name, branch, source, new, git)).await
            }
            AddedHead::At(revision) => {
                let start = CommitStart::Revision(Some(revision));
                self.create_at_start(daemon, &repo, start, new, git).await
            }
            AddedHead::Copy { source, branch } => {
                (self.create_copy_in(daemon, &repo, &source, branch, new, git)).await
            }
            AddedHead::CopyLinked { path, branch } => {
                (self.copy_worktree_in(daemon, &repo, (&path, branch), new, git)).await
            }
            // A failed conversion takes its worktree down, which must
            // never be one the user made.
            AddedHead::Adopt(_) => Err(anyhow::anyhow!("a space without a worktree adopts none")),
        };
        if created.is_err() {
            self.undo_failed_worktree(daemon, &chat).await;
        }
        created
    }

    async fn converted_branch(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        branch: String,
        base: Option<String>,
    ) -> Result<(String, shoal_refs::BranchName, WorkspaceSource)> {
        shoal_refs::check_branch_name(&branch)?;
        let source = self.converted_source(daemon, repo, &branch, base).await?;
        let (name, branch) = match &source {
            WorkspaceSource::Existing { branch, .. } => {
                (branch.name.to_string(), branch.name.clone())
            }
            WorkspaceSource::New { .. } => {
                let allocated = self.available_branch(repo, &branch).await?;
                (branch, allocated)
            }
        };
        Ok((name, branch, source))
    }

    async fn converted_source(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        branch: &str,
        base: Option<String>,
    ) -> Result<WorkspaceSource> {
        if !self.branch_exists(repo, branch).await? {
            return Ok(WorkspaceSource::New { base });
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

    /// Its creation recorded the undo as it failed. The relocation may carry
    /// the undo out first, and a retry may have taken over from it since,
    /// which then begins no step.
    async fn undo_failed_worktree(&self, daemon: &dyn Daemon, chat: &SpaceId) {
        let undone = async {
            // Before the Git gate that the worktree's removal takes.
            let handover = self.claims.handovers([chat]).await?;
            let begun = self.begin_step(chat, Event::Proceed, Effect::GiveChatBack);
            if let Some((claim, conversion)) = begun.await? {
                self.give_chat_back(daemon, chat, &conversion).await;
                claim.release().await?;
            }
            handover.release().await
        };
        if let Err(error) = undone.await {
            crate::log!("space {chat} not taken out of its worktree: {error:#}");
        }
    }

    /// Call with the space's hand-over and the conversion's undo step claimed.
    pub(in crate::conversions) async fn give_chat_back(
        &self,
        daemon: &dyn Daemon,
        chat: &SpaceId,
        conversion: &Conversion,
    ) {
        if let Err(error) = self.take_down_and_give_back(daemon, chat, conversion).await {
            self.keep_failed_workspace(daemon, chat, &error).await;
        }
    }

    async fn keep_failed_workspace(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        error: &anyhow::Error,
    ) {
        crate::log!("space {id} not taken out of its worktree: {error:#}");
        let space = id.clone();
        let failed = (self.store).write(move |tx| {
            let failed = Event::UndoFailed;
            crate::conversions::pending::change(tx, &space, &failed).map(drop)
        });
        if let Err(error) = failed.await {
            crate::log!("failed undo of {id} not recorded: {error:#}");
        }
        let Ok(space) = self.space(&SpaceSelector::id(id)).await else {
            return;
        };
        let (name, number) = (space.name.clone(), space.number);
        let message = format!(
            "{name} did not leave its worktree after its setup failed: {error:#}; shoal setup {number} retries the setup",
            number = shoal_selectors::Selector::from(number)
        );
        let about = crate::notifications::About::space(&name, id);
        let kind = crate::notifications::AlertKind::RecoveryBlocked;
        (daemon
            .coordination()
            .notify_about(daemon.coordination_daemon(), about, kind, message))
        .await;
    }

    /// The workspace stays held as being removed throughout, so no setup or
    /// command starts there.
    async fn take_down_and_give_back(
        &self,
        daemon: &dyn Daemon,
        chat: &SpaceId,
        conversion: &Conversion,
    ) -> Result<()> {
        let Pending::Workspace(to) = &conversion.pending else {
            return Ok(());
        };
        let reservation = match self.hold_given_back(chat, &to.execution).await? {
            GivingBack::Held(reservation) => {
                let workspace = self.workspace_by_id(chat).await?;
                if let Err(error) = self.remove_converted_worktree(daemon, &workspace).await {
                    self.release_lifecycle(reservation, None).await?;
                    return Err(error);
                }
                Some(reservation)
            }
            GivingBack::WorkspaceGone => None,
            GivingBack::TakenOver => return Ok(()),
        };
        let (id, records, row) = (chat.clone(), self.records.clone(), to.chat.clone());
        let restored = self
            .store
            .write(move |tx| crate::conversions::record::restore_chat(tx, &*records, &id, &row))
            .await;
        let follow_ups = match (restored, reservation) {
            (Ok(follow_ups), reservation) => {
                if let Some(reservation) = reservation {
                    reservation.end();
                }
                follow_ups
            }
            (Err(error), Some(reservation)) => {
                self.release_lifecycle(reservation, None).await?;
                return Err(error);
            }
            (Err(error), None) => return Err(error),
        };
        self.follow_up(daemon, follow_ups).await
    }

    /// A retried creation or setup may have taken the workspace over since the
    /// undo began. Refuses while the workspace records an execution besides the
    /// chat's agent, which runs as `agent`: giving the chat back forgets those
    /// records.
    async fn hold_given_back(&self, id: &SpaceId, agent: &ExecutionId) -> Result<GivingBack> {
        let (id, agent, abandon) = (id.clone(), agent.clone(), self.abandoned());
        self.store
            .write(move |tx| {
                let conversion = crate::conversions::pending::conversion(&tx.state(), &id)?;
                let others = (crate::store::executions(&tx.state(), &id)?.into_iter())
                    .filter(|execution| execution.id != agent)
                    .map(|execution| execution.id.to_string())
                    .collect();
                let step = conversion.map(|conversion| conversion.step);
                match crate::conversions::decide::give_back(step, others) {
                    GiveBack::Hold => {}
                    GiveBack::TakenOver => return Ok(GivingBack::TakenOver),
                    GiveBack::Busy(others) => bail!(
                        "executions of the space still run: {}; it leaves its worktree once they end",
                        others.join(", ")
                    ),
                }
                let setting_up = [WorkspaceState::Preparing, WorkspaceState::Failed];
                match lifecycle::hold_space(tx, &id, &setting_up, WorkspaceState::Removing, abandon)? {
                    Hold::Held(reservation) => Ok(GivingBack::Held(reservation)),
                    Hold::Gone => Ok(GivingBack::WorkspaceGone),
                    Hold::Stale(state) => {
                        bail!("the space is {state}; it leaves its worktree once it ends that")
                    }
                }
            })
            .await
    }

    /// Goes through the removal's own step, since giving the chat back deletes
    /// the records of what the workspace owns.
    async fn remove_converted_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<()> {
        let selector = crate::repository::Selector::from(workspace.repository_id().clone());
        let (repo, _git) = daemon.repositories().lock_repository(selector).await?;
        let registration = self.converted_registration(daemon, &repo, workspace);
        let registration = registration.await?;
        let (files, branch) = (FileRemoval::Force, BranchRemoval::Keep);
        (self.remove_worktree(
            daemon,
            (&repo, workspace, true),
            files,
            branch,
            registration,
        ))
        .await
        .with_context(|| format!("worktree of {} not removed", workspace.name))
        .map(drop)
    }

    /// Records the directory's identity so a deletion that stops partway can be
    /// finished.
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

enum GivingBack {
    Held(Reservation),
    WorkspaceGone,
    TakenOver,
}

#[cfg(test)]
mod tests;
