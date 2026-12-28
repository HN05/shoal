use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use shoal_core::{config, repository::Selector};
use shoal_daemon_base::claims::handovers::{HandoverAuthority, Handovers};
use shoal_daemon_base::claims::{Claim, ClaimKind, records as claims};
use shoal_daemon_base::gates::Gate;
use shoal_daemon_base::log;
use shoal_daemon_base::ownership::{
    has_directory_identity,
    paths::{contains_protected_directory, is_real_directory},
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::model::{Repository, RepositoryRemoval, Workspace};
use shoal_store as store;
use shoal_store::Key;
use shoal_store::repositories::RegisteredRepositoryWriter;

use crate::{Repositories, daemon::Daemon, seed::state::SeedStop};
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

struct Progress {
    /// `None` when the checkout was already missing.
    directory_id: Option<String>,
    deleting_files: bool,
    workspace_paths: Vec<PathBuf>,
}

#[derive(Clone, Copy)]
pub(crate) struct RemovalRun<'a> {
    pub(crate) registry: &'a Claim,
    /// Covers every space the removal takes.
    pub(crate) handovers: HandoverAuthority,
    pub(crate) unattended: bool,
    pub(crate) foreign_worktrees: ForeignWorktrees,
}

struct Creation {
    worktree: WorktreeId,
    worker: Option<SpaceId>,
}

/// What a removal holds: the hand-overs of the spaces it takes, so no
/// conversion starts an agent in them, the registry claim, so registration
/// cannot adopt or allocate a path meanwhile, the repository's fetch and Git
/// gates, which also serialize it with workspace creation, branch refresh and
/// reconciliation, and its stopped seed.
struct Held {
    handovers: Handovers,
    registry: Claim,
    _path: Gate,
    _fetch: Gate,
    _git: Gate,
    _seed: SeedStop,
}

impl Repositories {
    pub async fn remove(
        &self,
        daemon: &dyn Daemon,
        selector: impl Into<Selector>,
        foreign_worktrees: ForeignWorktrees,
    ) -> Result<RepositoryRemoval> {
        let selector = selector.into();
        let (repo, held) = self.lock_for_removal(selector).await?;
        let run = RemovalRun {
            registry: &held.registry,
            handovers: held.handovers.authority(),
            unattended: false,
            foreign_worktrees,
        };
        self.remove_locked(daemon, repo, run).await
    }

    /// One that fails is logged and stays for a retry, and the others go on.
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
        let (repo, held) = self.lock_for_removal(id.into()).await?;
        let run = RemovalRun {
            registry: &held.registry,
            handovers: held.handovers.authority(),
            unattended: true,
            foreign_worktrees: ForeignWorktrees::Refuse,
        };
        if !self.contribution_removal_due(&repo, run).await? {
            return Ok(None);
        }
        self.remove_locked(daemon, repo, run).await.map(Some)
    }

    /// A removal that finds something left is withdrawn, so the repository takes
    /// new work again.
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

    async fn withdraw_removal(&self, id: &RepositoryId, registry: &Claim) -> Result<()> {
        let (id, claim) = (id.clone(), registry.id());
        self.store
            .write(move |tx| operation::withdraw(tx, &id, claim))
            .await
    }

    /// Removing a workspace hands over the agent of a chat that became it, so
    /// the hand-overs of every space the removal takes come first, together.
    /// A space opened or moved below them before the gates closed is planned
    /// again; one that comes later still fails the removal, which is retried,
    /// rather than waits here.
    async fn lock_for_removal(&self, selector: Selector) -> Result<(Repository, Held)> {
        let id = self.repository(selector).await?.id;
        loop {
            let planned = crate::contents::spaces_removed_with(&self.store.state(), &id);
            let handovers = self.claims.handovers(&planned).await?;
            let (repo, held) = self.close_for_removal(&id, handovers).await?;
            let taken = crate::contents::spaces_removed_with(&self.store.state(), &id);
            if taken.is_subset(&planned) {
                return Ok((repo, held));
            }
        }
    }

    async fn close_for_removal(
        &self,
        id: &RepositoryId,
        handovers: Handovers,
    ) -> Result<(Repository, Held)> {
        let registry = self.claims.registry().await?;
        let repo = self.repository(id).await?;
        loop {
            let seed = self.pause_seed_build(&repo.id).await;
            let path = self.gates.lock_repository_path(&repo.id).await;
            let fetch = self.gates.lock_fetch(&repo.id).await;
            let git = self.gates.lock_git(&repo.id).await;
            if let Some(creation) = self.active_creation(&repo.id).await? {
                if let Some(worker) = creation.worker {
                    self.stop_seed_wait(&worker);
                }
                drop((git, fetch, path, seed));
                self.claims.wait_for_creation(&creation.worktree).await?;
                continue;
            }
            let held = Held {
                handovers,
                registry,
                _path: path,
                _fetch: fetch,
                _git: git,
                _seed: seed.stop().await,
            };
            return Ok((repo, held));
        }
    }

    async fn active_creation(&self, id: &RepositoryId) -> Result<Option<Creation>> {
        let id = id.clone();
        self.store
            .read(move |db| {
                let state = db.state();
                let active = store::spaces::workspace_rows(state).find(|row| {
                    row.repository_id == id
                        && claims::held(state, ClaimKind::Creation, row.id.as_str())
                });
                Ok(active.map(|row| Creation {
                    worktree: row.id.clone(),
                    worker: store::spaces::worker(state, row).map(|space| space.id.clone()),
                }))
            })
            .await
    }

    /// The caller holds the repository's Git gates and the registry claim of
    /// `run`.
    async fn remove_locked(
        &self,
        daemon: &dyn Daemon,
        repo: Repository,
        run: RemovalRun<'_>,
    ) -> Result<RepositoryRemoval> {
        self.ensure_no_move_or_borrower(&repo.id)?;
        let worktrees = self.repository_worktrees(&repo.id).await?;
        self.check_repository_boundaries(&repo, &worktrees).await?;
        // A gate run works in the checkout and writes into `.gate`.
        daemon.gate().ensure_no_gate_runs_in(&repo.id).await?;
        daemon.runner().delete_runner_of_removed(&repo).await?;
        let progress = self.removal_progress(&repo).await?;
        let workspace_paths = progress.with_paths_of(&worktrees);
        let identity = progress.directory_id.as_deref();
        verify_directory(&repo.path, identity, progress.deleting_files)?;
        if progress.deleting_files {
            ensure!(
                !crate::contents::repository_has_spaces(&self.store.state(), &repo.id),
                "repository has spaces after file deletion began"
            );
        } else {
            let removal = self.remove_repository_spaces(
                daemon,
                &repo,
                &worktrees,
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
            workspaces_removed: spaces_listed_in(&worktrees),
            workspace_paths,
        })
    }

    fn ensure_no_move_or_borrower(&self, id: &RepositoryId) -> Result<()> {
        let state = self.store.state();
        store::ensure_repository_not_moving(&state, id)?;
        self.records.leases().ensure_no_external_leases(&state, id)
    }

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
        for workspace in workspaces {
            daemon
                .removals()
                .ensure_removable_workspace(workspace)
                .await?;
        }
        (self.record_removal(&repo.id, identity, workspace_paths, run)).await?;
        for id in self.spaces_deepest_first(&repo.id) {
            // Another removal took it meanwhile, or that of one before it.
            let Some(space) = daemon.spaces().find_space(&id).await? else {
                continue;
            };
            daemon
                .removals()
                .remove_for_repository(&id, run.handovers)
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

    /// Each comes before the spaces whose removals take it first, so that each
    /// goes through its own removal, which takes a workspace while it is being
    /// prepared, rather than through theirs.
    fn spaces_deepest_first(&self, id: &RepositoryId) -> Vec<SpaceId> {
        let state = self.store.state();
        let mut spaces = crate::contents::repository_spaces(&state, id);
        spaces.sort_by_cached_key(|space| {
            std::cmp::Reverse(self.records.spaces().removal_depth(&state, space))
        });
        spaces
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

    async fn check_deletion_boundaries(
        &self,
        repo: &Repository,
        workspaces: &[Workspace],
        deleted: &[PathBuf],
    ) -> Result<()> {
        let other_repositories = self.list();
        let other_worktrees = self.worktrees().await?;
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
            for other in &other_worktrees {
                let removed = (workspaces.iter())
                    .any(|w| w.repository.worktree.id == other.repository.worktree.id);
                ensure!(
                    removed || !other.path.starts_with(deleted),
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
                    !crate::contents::repository_has_spaces(&tx.state(), &id),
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

/// The rows and records that name it follow. Returns whether it had one.
fn delete_registration(tx: &store::Write<'_>, id: &RepositoryId) -> bool {
    tx.remove(&RegisteredRepositoryWriter::new(), &Key::new(id.as_str()))
}

impl Progress {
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
                    .ensure_no_external_leases(&tx.state(), &id)?;
                let checked = Event::Checked {
                    directory_id: identity.as_deref(),
                    workspace_paths: &workspace_paths,
                    unattended,
                };
                operation::record(tx, &id, &checked, claim)
            })
            .await
    }

    /// None while the checkout is missing or is no plain repository, whose
    /// removal is refused for that instead.
    pub async fn worktrees_outside_shoal(&self, repo: &Repository) -> Result<Vec<PathBuf>> {
        if !is_real_directory(&repo.path)? || checkout::check_plain(repo).await.is_err() {
            return Ok(Vec::new());
        }
        let worktrees = self.repository_worktrees(&repo.id).await?;
        checkout::worktrees_outside_shoal(repo, &worktrees).await
    }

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

fn spaces_listed_in(worktrees: &[Workspace]) -> usize {
    let spaces: HashSet<&SpaceId> = worktrees.iter().map(|worktree| &worktree.id).collect();
    spaces.len()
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
