//! Merging one worktree's work into another of its repository: its branch
//! merges and its uncommitted files come along as uncommitted changes.
use anyhow::{Context as _, Result, ensure};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_refs::{BranchName, CommitId};
use std::path::{Path, PathBuf};

use crate::daemon::Daemon;
use crate::forge::items::action::MergeMethod;
use crate::git::fold::{self, Fold};
use crate::git::merge_into::{Source, Target};
use crate::model::{MergedWorktree, Workspace, WorktreeMerge, WorktreeRef};
use crate::notifications::AlertKind;
use crate::scope::Caller;
use crate::state::WorkspaceState;
use crate::workspace::reservation::RemovalRules;
use crate::workspace::squash_message;
use crate::{Spaces, repository::Selector};
use shoal_daemon_base::workspace_heads::current_head;

struct Side {
    worktree: WorktreeRef,
    path: PathBuf,
    branch: BranchName,
    head: CommitId,
}

impl Side {
    async fn read(worktree: WorktreeRef, workspace: &Workspace, purpose: &str) -> Result<Self> {
        Ok(Self {
            worktree,
            path: workspace.path.clone(),
            branch: workspace.require_branch(purpose)?.clone(),
            head: current_head(workspace).await?,
        })
    }
}

struct Merge {
    source: Side,
    into: Side,
    method: MergeMethod,
    message: Option<String>,
}

impl Merge {
    /// A merge that conflicts or touches uncommitted files changes nothing.
    async fn run(self, repo: &Path) -> Result<MergedWorktree> {
        let Self {
            source,
            into,
            method,
            message,
        } = self;
        let folded = fold::fold(Fold {
            repo,
            source: Some(Source {
                branch: &source.branch,
                commit: &source.head,
                method,
                message: message.as_deref(),
            }),
            carry_from: Some(&source.path),
            into: Target {
                branch: &into.branch,
                commit: &into.head,
                worktree: Some(&into.path),
            },
        });
        let folded = folded.await?;
        let merged = folded.merged.context("the merge reported no commit")?;
        Ok(MergedWorktree {
            worktree: source.worktree,
            into: into.worktree,
            branch: source.branch,
            into_branch: into.branch,
            method,
            commit: merged.commit,
            commits: folded.commits,
            updated: merged.updated,
            fast_forward: merged.fast_forward,
            carried: folded.carried,
        })
    }
}

/// What the merge changed in the worktree that took it, if anything.
fn arrived(merged: &MergedWorktree) -> Option<String> {
    let mut sentences = Vec::new();
    if merged.updated {
        sentences.push(format!(
            "{} merged into {} here, which is now at {}.",
            merged.branch, merged.into_branch, merged.commit
        ));
    }
    if !merged.carried.is_empty() {
        sentences.push(format!(
            "Uncommitted files of {} are uncommitted changes here: {}.",
            merged.worktree.label(),
            merged.carried.join(", ")
        ));
    }
    (!sentences.is_empty()).then(|| sentences.join(" "))
}

impl Spaces {
    pub async fn merge_worktrees(
        &self,
        daemon: &dyn Daemon,
        merge: &WorktreeMerge,
        caller: &Caller,
    ) -> Result<MergedWorktree> {
        let source = self.selected_worktree(&merge.worktree)?;
        let into = self.selected_worktree(&merge.into)?;
        ensure!(
            source.id != into.id,
            "{} cannot merge into itself; name another worktree with --into",
            into.label()
        );
        let source_side = self.merging_workspace(&source.id).await?;
        let into_side = self.merging_workspace(&into.id).await?;
        ensure!(
            source_side.repository_id() == into_side.repository_id(),
            "{} and {} are of different repositories, and only worktrees of one repository merge",
            source.label(),
            into.label()
        );
        // Held until the files are written, so no removal deletes the source
        // meanwhile.
        let (repo, _git) = daemon
            .repositories()
            .lock_repository(Selector::from(into_side.repository_id()))
            .await?;
        self.verify_worktree_by_id(daemon, &source.id).await?;
        self.verify_worktree_by_id(daemon, &into.id).await?;
        let rules = RemovalRules::default();
        let reserved = self
            .reserve_worktree_lifecycle(&into_side, WorkspaceState::Updating, rules)
            .await?;
        let merged = async {
            let settings = daemon.settings().workspace_settings(&into_side).await?;
            let method = (merge.method.or(settings.merge.method)).unwrap_or(MergeMethod::Merge);
            let message = squash_message(method, merge.message.as_deref())?;
            let merge = Merge {
                source: Side::read(source, &source_side, "merging its branch").await?,
                into: Side::read(into, &into_side, "taking another branch").await?,
                method,
                message,
            };
            merge.run(&repo.path).await
        }
        .await;
        self.release_lifecycle(reserved, into_side.error.clone())
            .await?;
        let merged = merged?;
        self.tell_worker(daemon, &merged, caller).await;
        Ok(merged)
    }

    /// The agent that works where the merge landed finds its HEAD moved and
    /// files it never wrote.
    async fn tell_worker(&self, daemon: &dyn Daemon, merged: &MergedWorktree, caller: &Caller) {
        let state = self.store.state();
        let worker = shoal_store::spaces::working_in(&state, &merged.into.id)
            .map(|worker| worker.id.clone())
            .find(|worker| caller.space_id != *worker);
        let (Some(worker), Some(message)) = (worker, arrived(merged)) else {
            return;
        };
        let queued = (daemon.messages())
            .queue_agent_message(&worker, AlertKind::WorktreeMerged, message)
            .await;
        if let Err(error) = queued {
            crate::log!("merge into {} not told: {error:#}", merged.into.label());
        }
    }

    /// The worktree as the space that works there sees it, or else another
    /// with access to it.
    async fn merging_workspace(&self, worktree: &WorktreeId) -> Result<Workspace> {
        let state = self.store.state();
        let worker = (shoal_store::spaces::working_in(&state, worktree).next())
            .map(|worker| worker.id.clone());
        let acting = crate::accesses::records::acting_in(&state, worktree, worker.as_ref())
            .with_context(|| format!("no space has access to worktree {worktree}"))?;
        self.workspace_in(&acting, worktree).await
    }
}

#[cfg(test)]
mod tests;
