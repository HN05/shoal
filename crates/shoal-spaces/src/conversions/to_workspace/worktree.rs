//! The worktree of a chat that becomes a workspace. See
//! `docs/design/spaces.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, bail};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use crate::conversions::decide::GiveBack;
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
        // Held until the worktree is checked or the chat given back, so no
        // relocation hands the chat's agent over to a workspace that goes.
        let handovers = &self.conversion_handovers;
        (handovers.hold(self.create_converted(daemon, converting, branch, base, options))).await
    }

    /// As [`Self::create_converted_workspace`] does, once the hand-overs
    /// are held.
    pub(super) async fn create_converted(
        &self,
        daemon: &dyn Daemon,
        converting: Converting,
        branch: String,
        base: Option<String>,
        options: CreationOptions,
    ) -> Result<Workspace> {
        let Some(repository) = converting.chat.repository_id().cloned() else {
            bail!("a chat without a repository cannot become a workspace");
        };
        let (repo, git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(repository))
            .await?;
        shoal_refs::check_branch_name(&branch)?;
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
            labels: converting.chat.labels.clone(),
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
        // Its creation recorded the undo as it failed. A retry may have
        // taken over from it since, which then begins no step.
        let begun = self.begin_step(chat, Event::Proceed, Effect::GiveChatBack);
        match begun.await {
            Ok(Some((claim, conversion))) => {
                self.give_chat_back(daemon, chat, &conversion).await;
                drop(claim);
            }
            Ok(None) => {}
            Err(error) => crate::log!("chat {chat} not given back: {error:#}"),
        }
    }

    /// Gives the chat back once. When that fails, the workspace stays,
    /// failed, its conversion waits for its repair, and the user hears of
    /// it. Call with the hand-overs held and the conversion's undo step
    /// claimed.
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

    /// Records that the chat was not given back, and tells the user.
    async fn keep_failed_workspace(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        error: &anyhow::Error,
    ) {
        crate::log!("chat {id} not given back: {error:#}");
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
            "{name} did not become a chat again after its worktree failed: {error:#}; it stays a workspace, whose setup shoal setup {number} retries",
            number = shoal_selectors::Selector::from(number)
        );
        let about = crate::notifications::About::space(&name, id);
        let kind = crate::notifications::AlertKind::RecoveryBlocked;
        (daemon
            .coordination()
            .notify_about(daemon.coordination_daemon(), about, kind, message))
        .await;
    }

    /// Takes down what the workspace's creation made, then gives the chat
    /// its row back, which ends `conversion`. The workspace stays held as
    /// being removed throughout, so no setup or command starts there. When
    /// a step fails, the workspace returns to its state with what it still
    /// owns.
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
            // The retry owns the workspace now.
            GivingBack::TakenOver => return Ok(()),
        };
        let (id, records, row) = (chat.clone(), self.records.clone(), to.chat.clone());
        let restored = self
            .store
            .write(move |tx| crate::conversions::record::restore_chat(tx, &*records, &id, &row))
            .await;
        let follow_ups = match (restored, reservation) {
            // Giving the chat back deleted the workspace, and its hold with
            // it.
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

    /// Holds the workspace of the space `id` as being removed while its
    /// conversion still gives the chat back, which a retried creation or
    /// setup may have taken over from since the undo began. Refuses while
    /// the workspace records an execution besides the chat's agent, which
    /// runs as `agent`: giving the chat back forgets those records.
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
                        "executions of the workspace still run: {}; the chat is given back once they end",
                        others.join(", ")
                    ),
                }
                let setting_up = [WorkspaceState::Preparing, WorkspaceState::Failed];
                match lifecycle::hold_space(tx, &id, &setting_up, WorkspaceState::Removing, abandon)? {
                    Hold::Held(reservation) => Ok(GivingBack::Held(reservation)),
                    Hold::Gone => Ok(GivingBack::WorkspaceGone),
                    Hold::Stale(state) => {
                        bail!("the workspace is {state}; its chat is given back once it ends that")
                    }
                }
            })
            .await
    }

    /// Its containers, simulators and worktree, which a creation that
    /// failed made, through the removal's own step, since giving the chat
    /// back deletes the records of what the workspace owns. No setup or
    /// hook ran there.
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
            (&repo.path, workspace, true),
            files,
            branch,
            registration,
        ))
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

/// What [`Spaces::hold_given_back`] found.
enum GivingBack {
    /// The workspace is held as being removed until the chat is given back.
    Held(Reservation),
    /// The workspace went, and only the chat's record is given back.
    WorkspaceGone,
    /// A retried creation or setup took the workspace over, and the
    /// conversion no longer gives the chat back.
    TakenOver,
}

#[cfg(test)]
mod tests;
