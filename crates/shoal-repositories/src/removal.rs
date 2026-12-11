//! Explicit repository deletion, retaining ownership and progress for retries.
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use futures_util::FutureExt;
use shoal_core::{config, repository::Selector};
use shoal_daemon_base::claims::{Claim, ClaimKind};
use shoal_daemon_base::gates::Gate;
use shoal_daemon_base::log;
use shoal_daemon_base::ownership::{
    has_directory_identity,
    paths::{contains_protected_directory, is_real_directory},
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    model::{Repository, RepositoryRemoval, Workspace},
    state::WorkspaceState,
};
use shoal_store as store;
use shoal_store::Key;
use shoal_store::repositories::RegisteredRepositoryWriter;

use crate::{
    Repositories,
    daemon::Daemon,
    seed::state::{SeedPause, SeedStop},
};
use checkout::Deletion;
pub use checkout::ForeignWorktrees;
use decide::Event;
use operation::{Removal, recorded};
pub(crate) use operation::{RemovalRecord, begin};
use steps::RemovalState;

mod checkout;
mod decide;
mod files;
mod operation;
mod steps;

/// Persisted progress of an interrupted removal.
struct Progress {
    /// Identity of the checkout directory when removal began; `None` when it
    /// was already missing.
    directory_id: Option<String>,
    /// Workspaces are gone and file deletion has started.
    deleting_files: bool,
    workspace_paths: Vec<PathBuf>,
}

/// One run of a removal: the registry claim that carries out its steps,
/// whether cleanup started it rather than someone asking, and what it does
/// with the checkout's worktrees outside Shoal.
#[derive(Clone, Copy)]
pub(crate) struct RemovalRun<'a> {
    pub(crate) registry: &'a Claim,
    pub(crate) unattended: bool,
    pub(crate) foreign_worktrees: ForeignWorktrees,
}

/// What a removal holds: the registry claim, so registration cannot adopt
/// or allocate a path meanwhile, the repository's fetch and Git gates, which
/// also serialize it with workspace creation, branch refresh and
/// reconciliation, and its stopped seed.
struct Held {
    registry: Claim,
    _fetch: Gate,
    _git: Gate,
    _seed: SeedStop,
}

impl Repositories {
    /// Remove the repository `selector` names, with its spaces and the
    /// files Shoal keeps for it, doing with its checkout's worktrees outside
    /// Shoal what `foreign_worktrees` says.
    pub async fn remove(
        &self,
        daemon: &dyn Daemon,
        selector: impl Into<Selector>,
        foreign_worktrees: ForeignWorktrees,
    ) -> Result<RepositoryRemoval> {
        let selector = selector.into();
        // Removing a workspace hands over the agent of a chat that became it,
        // so the hand-overs come first, before the gates, as a conversion
        // takes them before the Git gate.
        let removal = async {
            let (repo, held) = self.lock_for_removal(selector).await?;
            let run = RemovalRun {
                registry: &held.registry,
                unattended: false,
                foreign_worktrees,
            };
            self.remove_locked(daemon, repo, run).await.map(Some)
        };
        let removed = daemon.removals().hold_handovers(removal.boxed()).await?;
        removed.context("the repository's removal removed nothing")
    }

    /// Finish each removal a stopped daemon left, from the state it
    /// recorded. One that fails is logged and stays for a retry, and the
    /// others go on.
    pub async fn resume_removals(&self, daemon: &dyn Daemon) {
        let pending = match operation::pending(&self.store.state()) {
            Ok(pending) => pending,
            Err(error) => return log!("interrupted repository removals not read: {error:#}"),
        };
        for removal in pending {
            // An exit waits for a removal under way rather than cut it off.
            let _pass = self.gates.background_pass().await;
            let id = &removal.repository;
            // Cleanup's removal checks again whether anything of the
            // repository is left, such as work added while the daemon was
            // down. A removal the user forced deletes no worktree outside
            // Shoal unasked: they retry it with the force.
            let resumed = match removal.unattended {
                true => self
                    .remove_finished_contribution(daemon, id)
                    .await
                    .map(drop),
                false => (self.remove(daemon, id, ForeignWorktrees::Refuse).await).map(drop),
            };
            if let Err(error) = resumed {
                log!("removal of repository {id} not finished: {error:#}");
            }
        }
    }

    /// Remove a contribution repository nothing of which is left, checked
    /// again under the gates workspace creation takes; `None` when something
    /// is, in its records or its checkout. The check of the records records
    /// the removal, which refuses new work from then on. One that began
    /// deleting files finishes without a check.
    pub(crate) async fn remove_finished_contribution(
        &self,
        daemon: &dyn Daemon,
        id: &RepositoryId,
    ) -> Result<Option<RepositoryRemoval>> {
        // The hand-overs first, as [`Self::remove`] takes them.
        let removal = async {
            let (repo, held) = self.lock_for_removal(id.into()).await?;
            let run = RemovalRun {
                registry: &held.registry,
                unattended: true,
                foreign_worktrees: ForeignWorktrees::Refuse,
            };
            if !self.contribution_removal_due(&repo, run).await? {
                return Ok(None);
            }
            self.remove_locked(daemon, repo, run).await.map(Some)
        };
        daemon.removals().hold_handovers(removal.boxed()).await
    }

    /// Whether cleanup's removal of the contribution `repo` goes on: it began
    /// deleting files, or nothing of the repository is left. A removal that
    /// finds something left is withdrawn, so the repository takes new work
    /// again.
    async fn contribution_removal_due(
        &self,
        repo: &Repository,
        run: RemovalRun<'_>,
    ) -> Result<bool> {
        if self.removal_progress(repo).await?.deleting_files {
            return Ok(true);
        }
        let due = repo.contribution
            && !self.checkout_has_work(repo).await?
            && self.begin_contribution_removal(repo, run.registry).await?;
        if !due {
            self.withdraw_removal(&repo.id, run.registry).await?;
        }
        Ok(due)
    }

    /// Withdraw cleanup's removal of the repository `id`, while it has
    /// deleted nothing.
    async fn withdraw_removal(&self, id: &RepositoryId, registry: &Claim) -> Result<()> {
        let (id, claim) = (id.clone(), registry.id());
        self.store
            .write(move |tx| operation::withdraw(tx, &id, claim))
            .await
    }

    /// The repository `selector` names, with the gates its removal holds
    /// taken and the creations under way in it ended.
    async fn lock_for_removal(&self, selector: Selector) -> Result<(Repository, Held)> {
        let registry = self.claims.registry().await?;
        let repo = self.repository(selector).await?;
        let seed = self.pause_seed_build(&repo.id).await;
        let fetch = self.gates.lock_fetch(&repo.id).await;
        let git = self.gates.lock_git(&repo.id).await;
        let seed = self.settle_creations(&repo.id, seed).await?;
        let held = Held {
            registry,
            _fetch: fetch,
            _git: git,
            _seed: seed,
        };
        Ok((repo, held))
    }

    /// Wait for the creations under way in the repository `id`, whose Git
    /// gate the caller holds, to end, then stop its `paused` seed: a
    /// creation clones the seed's snapshot before it ends.
    async fn settle_creations(&self, id: &RepositoryId, paused: SeedPause) -> Result<SeedStop> {
        for workspace in self.repository_workspaces(id).await? {
            if workspace.state == WorkspaceState::Preparing {
                // No creation starts under the Git gate, which a creation
                // under way no longer holds.
                (self.claims)
                    .released(ClaimKind::Creation, workspace.id.as_str())
                    .await?;
            }
        }
        Ok(paused.stop().await)
    }

    /// Remove the repository; the caller holds its Git gates and the
    /// registry claim of `run`.
    async fn remove_locked(
        &self,
        daemon: &dyn Daemon,
        repo: Repository,
        run: RemovalRun<'_>,
    ) -> Result<RepositoryRemoval> {
        self.ensure_no_move_or_borrower(&repo.id).await?;
        let workspaces = self.repository_workspaces(&repo.id).await?;
        self.check_repository_boundaries(&repo, &workspaces).await?;
        // A gate run works in the checkout and writes into `.gate`.
        daemon.gate().ensure_no_gate_runs_in(&repo.id).await?;
        daemon.runner().delete_runner_of_removed(&repo).await?;
        let progress = self.removal_progress(&repo).await?;
        let workspace_paths = progress.with_paths_of(&workspaces);
        let identity = progress.directory_id.as_deref();
        verify_directory(&repo.path, identity, progress.deleting_files)?;
        if progress.deleting_files {
            ensure!(
                self.spaces_deepest_first(&repo.id).await?.is_empty(),
                "repository has spaces after file deletion began"
            );
        } else {
            let removal = self.remove_repository_spaces(
                daemon,
                &repo,
                &workspaces,
                identity,
                &workspace_paths,
                run,
            );
            removal.await?;
        }
        verify_directory(&repo.path, identity, true)?;
        self.delete_files(daemon, &repo).await?;
        // Before the registration goes, so a removal that stops meanwhile
        // cleans the entries when it is retried.
        let cleaned = daemon
            .agents()
            .trust_removed(&repo, workspace_paths.clone())
            .await;
        self.unregister(&repo.id).await?;
        if cleaned {
            daemon.agents().forget_agent_environments(&repo).await;
        }
        Ok(RepositoryRemoval {
            removed: true,
            repository_id: repo.id,
            path: repo.path,
            workspaces_removed: workspaces.len(),
            workspace_paths,
        })
    }

    /// Refuse a repository an unfinished move may leave in either place, or
    /// whose checkout another repository's workspace borrows as a resource.
    async fn ensure_no_move_or_borrower(&self, id: &RepositoryId) -> Result<()> {
        let (id, records) = (id.to_owned(), self.records.clone());
        self.store
            .read(move |db| {
                store::ensure_repository_not_moving(db.state(), &id)?;
                records.leases().ensure_no_external_leases(db, &id)
            })
            .await
    }

    /// The progress an interrupted removal of `repo` recorded, or that of
    /// one starting now.
    async fn removal_progress(&self, repo: &Repository) -> Result<Progress> {
        Ok(match recorded(&self.store.state(), &repo.id)? {
            Some(Removal { state, record, .. }) => Progress {
                directory_id: record.directory_id,
                deleting_files: state == RemovalState::DeletingFiles,
                workspace_paths: record.workspace_paths,
            },
            None => Progress {
                directory_id: shoal_daemon_base::ownership::paths::real_directory_identity(
                    &repo.path,
                )?,
                deleting_files: false,
                workspace_paths: Vec::new(),
            },
        })
    }

    /// Verify ownership of every workspace, record the removal with
    /// `workspace_paths`, remove the repository's spaces, then mark the
    /// checkout ready for deletion.
    async fn remove_repository_spaces(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspaces: &[Workspace],
        identity: Option<&str>,
        workspace_paths: &[PathBuf],
        run: RemovalRun<'_>,
    ) -> Result<()> {
        if identity.is_some() {
            // Refused before anything goes; the deletion waits for the
            // spaces' removals.
            drop(self.plan_foreign_deletion(repo, workspaces, run).await?);
        } else {
            ensure!(
                workspaces.is_empty(),
                "repository checkout is missing; restore it before removing its workspaces"
            );
        }
        // Establish ownership for every workspace before deleting any of them.
        for workspace in workspaces {
            daemon
                .removals()
                .ensure_removable_workspace(workspace)
                .await?;
        }
        (self.record_removal(&repo.id, identity, workspace_paths, run)).await?;
        for id in self.spaces_deepest_first(&repo.id).await? {
            // Another removal took it meanwhile, or that of one before it.
            let Some(space) = daemon.spaces().find_space(&id).await? else {
                continue;
            };
            daemon
                .removals()
                .remove_for_repository(&id)
                .await
                .with_context(|| {
                    format!("remove space {}; repository retained for retry", space.name)
                })?;
        }
        verify_directory(&repo.path, identity, false)?;
        if identity.is_some() {
            // External Git commands may have created a worktree during cleanup.
            let deletion = self.plan_foreign_deletion(repo, &[], run).await?;
            deletion.run(&repo.path).await?;
        }
        self.record_files_deleting(&repo.id, run.registry).await
    }

    /// The IDs of the spaces of the repository `id`, workspaces and chats,
    /// each before the spaces whose removals take it first, so that each
    /// goes through its own removal, which takes a workspace while it is
    /// being prepared, rather than through theirs.
    async fn spaces_deepest_first(&self, id: &RepositoryId) -> Result<Vec<SpaceId>> {
        let (id, records) = (id.to_owned(), self.records.clone());
        (self.store)
            .read(move |tx| {
                let mut ordered = crate::contents::repository_spaces(tx, &id)?
                    .into_iter()
                    .map(|space| Ok((records.spaces().removal_depth(tx.state(), &space), space)))
                    .collect::<Result<Vec<_>>>()?;
                ordered.sort_by_key(|(depth, _)| std::cmp::Reverse(*depth));
                Ok(ordered.into_iter().map(|(_, space)| space).collect())
            })
            .await
    }

    async fn check_repository_boundaries(
        &self,
        repo: &Repository,
        workspaces: &[Workspace],
    ) -> Result<()> {
        // Removal deletes the checkout and the local config's directory.
        let local = repo.workspaces_dir.join(config::repo::LOCAL_DIR);
        (self.check_deletion_boundaries(repo, workspaces, &[repo.path.clone(), local])).await
    }

    /// Refuse deleting any of `deleted` for the removal of `repo` with
    /// `workspaces` where it holds Shoal's state, the home directory, or
    /// another repository or its workspace.
    async fn check_deletion_boundaries(
        &self,
        repo: &Repository,
        workspaces: &[Workspace],
        deleted: &[PathBuf],
    ) -> Result<()> {
        let other_repositories = self.list();
        let other_workspaces = self.workspaces().await?;
        for deleted in deleted {
            ensure!(
                !contains_protected_directory(deleted, &self.paths)?,
                "{} contains Shoal state or the home directory; refusing deletion",
                deleted.display()
            );
            for other in &other_repositories {
                for path in [&other.path, &other.workspaces_dir] {
                    ensure!(
                        other.id == repo.id || !path.starts_with(deleted),
                        "{} contains another registered repository: {}",
                        deleted.display(),
                        path.display()
                    );
                }
            }
            for other in &other_workspaces {
                ensure!(
                    workspaces.iter().any(|w| w.id == other.id) || !other.path.starts_with(deleted),
                    "{} contains another repository's workspace: {}",
                    deleted.display(),
                    other.name
                );
            }
        }
        Ok(())
    }

    async fn unregister(&self, id: &RepositoryId) -> Result<()> {
        let (id, records) = (id.to_owned(), self.records.clone());
        self.store
            .write(move |tx| {
                ensure!(
                    !crate::contents::repository_has_spaces(&tx.read(), &id)?,
                    "repository still has spaces"
                );
                records.leases().forget_repository_pools(tx, &id)?;
                records.spaces().forget_removed_spaces(tx, &id)?;
                records.triggers().forget_repository_triggers(tx, &id)?;
                ensure!(
                    delete_registration(tx, &id),
                    "repository registration disappeared during removal"
                );
                Ok(())
            })
            .await
    }
}

/// Deletes the registration of the repository `id`, which the rows and
/// records that name it follow. Returns whether it had one.
fn delete_registration(tx: &store::Write<'_>, id: &RepositoryId) -> bool {
    tx.remove(&RegisteredRepositoryWriter::new(), &Key::new(id.as_str()))
}

impl Progress {
    /// The workspace paths recorded so far, with those of `workspaces`.
    fn with_paths_of(&self, workspaces: &[Workspace]) -> Vec<PathBuf> {
        let mut paths = self.workspace_paths.clone();
        for workspace in workspaces {
            let path =
                std::fs::canonicalize(&workspace.path).unwrap_or_else(|_| workspace.path.clone());
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        paths
    }
}

impl Repositories {
    /// Record the removal of the repository `id` in `run` with the
    /// checkout's `identity` and the paths of its workspaces, unless another
    /// repository's workspace borrows its checkout.
    pub(crate) async fn record_removal(
        &self,
        id: &RepositoryId,
        identity: Option<&str>,
        workspace_paths: &[PathBuf],
        run: RemovalRun<'_>,
    ) -> Result<()> {
        let (id, identity, workspace_paths, records) = (
            id.clone(),
            identity.map(str::to_owned),
            workspace_paths.to_vec(),
            self.records.clone(),
        );
        let (claim, unattended) = (run.registry.id(), run.unattended);
        self.store
            .write(move |tx| {
                records
                    .leases()
                    .ensure_no_external_leases(&tx.read(), &id)?;
                let checked = Event::Checked {
                    directory_id: identity.as_deref(),
                    workspace_paths: &workspace_paths,
                    unattended,
                };
                operation::record(tx, &id, &checked, claim)
            })
            .await
    }

    /// The worktrees outside Shoal of the checkout of `repo`, which its
    /// removal refuses or deletes; none while the checkout is missing or is
    /// no plain repository, whose removal is refused for that instead.
    pub async fn worktrees_outside_shoal(&self, repo: &Repository) -> Result<Vec<PathBuf>> {
        if !is_real_directory(&repo.path)? || checkout::check_plain(repo).await.is_err() {
            return Ok(Vec::new());
        }
        let workspaces = self.repository_workspaces(&repo.id).await?;
        checkout::worktrees_outside_shoal(repo, &workspaces).await
    }

    /// The deletion of the worktrees outside Shoal of the checkout of
    /// `repo`, a plain repository, whose own worktrees are `workspaces`'s,
    /// as `run` allows it.
    async fn plan_foreign_deletion(
        &self,
        repo: &Repository,
        workspaces: &[Workspace],
        run: RemovalRun<'_>,
    ) -> Result<Deletion> {
        checkout::check_plain(repo).await?;
        let found = checkout::worktrees_outside_shoal(repo, workspaces).await?;
        let deletion = run.foreign_worktrees.plan(repo, found)?;
        (self.check_deletion_boundaries(repo, workspaces, deletion.paths())).await?;
        Ok(deletion)
    }

    /// Record under `registry` that the removal of the repository `id`
    /// deletes its files from now on, its spaces gone.
    pub(crate) async fn record_files_deleting(
        &self,
        id: &RepositoryId,
        registry: &Claim,
    ) -> Result<()> {
        let (id, claim) = (id.clone(), registry.id());
        self.store
            .write(move |tx| operation::record(tx, &id, &Event::SpacesRemoved, claim))
            .await
    }
}

fn verify_directory(path: &Path, expected: Option<&str>, allow_missing: bool) -> Result<()> {
    let unchanged = match (is_real_directory(path)?, expected) {
        (false, expected) => allow_missing || expected.is_none(),
        (true, Some(recorded)) => has_directory_identity(path, recorded)?,
        (true, None) => false,
    };
    ensure!(
        unchanged,
        "repository directory was replaced during removal; refusing deletion"
    );
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
