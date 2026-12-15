//! Verifying that a recorded Git worktree is still the workspace's before
//! execution, recovery or removal.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::refusal::{Reason, Refusal};
use crate::{
    fsutil::off_runtime,
    git,
    model::{Checkout, Workspace},
};
use anyhow::{Context, Result, ensure};
use shoal_daemon_base::ownership::{
    clear_owner, mark_owner, marked_owner, paths::matches_recorded_worktree_path, verify_marked,
};
use shoal_daemon_base::workspace_heads::current_head;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Whether the workspace's claim on the admin directory refuses another's:
/// its marker names it, or its record names the directory by any path. Only
/// the marker proves ownership. A recorded path alone keeps a directory from
/// passing to another workspace without a reclaim at it.
pub fn claims_git_dir(workspace: &Workspace, git_dir: &Path, marker: Option<&str>) -> bool {
    marker.is_some_and(|marker| names_worktree(workspace, marker))
        || records_git_dir(workspace, git_dir)
}

/// Whether `marker` names the worktree of `workspace`: by the worktree's
/// ID, or by the ID of the space working there, as releases before
/// worktrees had IDs of their own wrote it until something rewrites it
/// (#5715).
fn names_worktree(workspace: &Workspace, marker: &str) -> bool {
    marker == worktree_id(workspace).as_str() || marker == workspace.id.as_str()
}

/// The marker of `git_dir`, rewritten to name the worktree of `workspace`
/// where it names the space working there, as one the startup step could
/// not reach on a volume mounted later or in a worktree a cut-off
/// repository move took away does.
fn owned_marker(workspace: &Workspace, git_dir: &Path) -> Result<Option<String>> {
    let worktree = worktree_id(workspace).as_str();
    match marked_owner(git_dir)? {
        Some(marked) if marked != worktree && marked == workspace.id.as_str() => {
            mark_owner(git_dir, worktree)?;
            Ok(Some(worktree.to_owned()))
        }
        marked => Ok(marked),
    }
}

/// The ID its admin directory's owner marker names.
fn worktree_id(workspace: &Workspace) -> &WorktreeId {
    &workspace.repository.worktree.id
}

/// Compares real paths where both exist.
fn records_git_dir(workspace: &Workspace, git_dir: &Path) -> bool {
    let real = fs::canonicalize(git_dir).ok();
    workspace.checkout.git_dir().is_some_and(|recorded| {
        match (real.as_ref(), fs::canonicalize(recorded).ok()) {
            (Some(real), Some(recorded)) => recorded == *real,
            _ => recorded == git_dir,
        }
    })
}

/// The Git directory every worktree of a repository shares. It is read from
/// the checkout when a verification first needs it and kept for the rest of
/// one operation, which verifies its worktree's own directories afresh each
/// time.
pub struct CommonDir {
    checkout: PathBuf,
    read: tokio::sync::OnceCell<PathBuf>,
}

impl CommonDir {
    pub fn of(checkout: &Path) -> Self {
        Self {
            checkout: checkout.to_owned(),
            read: tokio::sync::OnceCell::new(),
        }
    }

    pub fn checkout(&self) -> &Path {
        &self.checkout
    }

    async fn path(&self) -> Result<&Path> {
        let read = self
            .read
            .get_or_try_init(|| git::common_dir(&self.checkout));
        Ok(read.await?)
    }
}

pub struct VerifiedWorktree {
    /// Whether recording its admin directory changed it. A failure leaves
    /// the existing record and marker, which verification just accepted.
    pub identity: Result<bool>,
}

impl Spaces {
    /// Validates and reactivates the workspace for a launch in it. A removed
    /// workspace fails rather than being created again.
    pub async fn reopen_workspace(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<crate::model::OpenedWorkspace> {
        let workspace = self.workspace(selector).await?;
        let (_repo, _guard) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        // The workspace may have gone while waiting for the repository.
        let workspace = self.workspace_by_id(&workspace.id).await?;
        self.reopen_owned_workspace(
            daemon,
            &workspace,
            workspace.branch().map(BranchName::as_str),
        )
        .await?;
        Ok(crate::model::OpenedWorkspace {
            workspace,
            reused: true,
        })
    }

    pub async fn reopen_owned_workspace(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        expected_branch: Option<&str>,
    ) -> Result<()> {
        self.check_reopen(daemon, workspace, expected_branch)
            .await?;
        self.touch(&workspace.id).await;
        Ok(())
    }

    /// Refuses a workspace that is not ready, no longer its verified
    /// worktree, or off `expected_branch`, without touching it.
    pub async fn check_reopen(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        expected_branch: Option<&str>,
    ) -> Result<()> {
        crate::target_checks::ready(workspace, workspace.state).require()?;
        self.verify_checkout(daemon, workspace, expected_branch)
            .await
    }

    /// `None` expects a detached HEAD.
    pub async fn verify_checkout(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        expected_branch: Option<&str>,
    ) -> Result<()> {
        self.verify_worktree(daemon, workspace).await?;
        let Some(expected_branch) = expected_branch else {
            let (_, branch) = git::head_and_branch(&workspace.path).await?;
            ensure!(
                branch.is_none(),
                "workspace {} is at a commit but its worktree is on a branch",
                workspace.name
            );
            return Ok(());
        };
        let actual = git::head_branch(&workspace.path).await?;
        ensure!(
            actual.as_ref().map(BranchName::as_str) == Some(expected_branch),
            "workspace {} is no longer on its recorded branch",
            workspace.name
        );
        Ok(())
    }

    /// With `on_branch`, it must also be on its recorded branch.
    pub async fn verify_workspace(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        on_branch: bool,
    ) -> Result<Workspace> {
        let workspace = self.workspace(selector).await?;
        self.verify_worktree(daemon, &workspace).await?;
        if on_branch {
            current_head(&workspace).await?;
        }
        Ok(workspace)
    }

    /// Refuses a workspace whose worktree Git has yet to create.
    pub async fn verify_worktree(&self, daemon: &dyn Daemon, workspace: &Workspace) -> Result<()> {
        self.verified_git_dir(daemon, workspace).await.map(drop)
    }

    /// As the verification read it.
    pub async fn verified_git_dir(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<PathBuf> {
        let common_dir = (self.common_dir(daemon, workspace).await)
            .map_err(|error| Refusal::wrap(Reason::NotReady, error))?;
        self.verify_worktree_against(workspace, &common_dir).await
    }

    /// `common_dir` is the repository's shared Git directory.
    async fn verify_worktree_against(
        &self,
        workspace: &Workspace,
        common_dir: &CommonDir,
    ) -> Result<PathBuf> {
        if workspace.checkout.unborn() {
            let name = &workspace.name;
            let message =
                format!("workspace {name} has no worktree yet; its preparation creates it");
            return Err(Refusal::new(Reason::NotReady, message).into());
        }
        self.verify_worktree_identity(workspace, common_dir)
            .await
            .map_err(|error| Refusal::wrap(Reason::NotReady, error))
    }

    /// Also accepts what is left of a worktree Git disowned, once the admin
    /// directory a cut-short creation left is recorded. Otherwise what a
    /// workspace that recorded no admin directory holds at its path is the
    /// user's to delete. `common_dir` is the repository's shared Git
    /// directory.
    pub async fn verify_removed_worktree(
        &self,
        workspace: &Workspace,
        common_dir: &CommonDir,
    ) -> Result<()> {
        if self.disowned(workspace, common_dir.checkout()).await? {
            return Ok(());
        }
        let workspace = &self.recover_git_dir(workspace, common_dir).await?;
        let verified = (self.verify_worktree_against(workspace, common_dir).await).map(drop);
        if workspace.checkout.git_dir().is_some() {
            return verified;
        }
        verified.with_context(|| {
            format!(
                "nothing proves {} is the worktree of {}, which never recorded one; delete it if nothing there is needed, then run shoal rm again",
                workspace.path.display(),
                workspace.name
            )
        })
    }

    /// Uses `common_dir` where the removal read it, else reads it now.
    pub async fn verify_removed_worktree_with(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        common_dir: Option<&CommonDir>,
    ) -> Result<()> {
        match common_dir {
            Some(common_dir) => self.verify_removed_worktree(workspace, common_dir).await,
            None => {
                let common_dir = self.common_dir(daemon, workspace).await?;
                self.verify_removed_worktree(workspace, &common_dir).await
            }
        }
    }

    /// Git marks an add as under way until its checkout finishes. Deleting
    /// what a cut-short add left for a workspace without a recorded admin
    /// directory lets its creation add the worktree again. `common_dir` is
    /// the repository's shared Git directory.
    pub async fn discard_unfinished_add(
        &self,
        workspace: &Workspace,
        common_dir: &CommonDir,
    ) -> Result<()> {
        if !workspace.checkout.unborn() {
            return Ok(());
        }
        let common_dir = common_dir.path().await?;
        if git::worktree::discard_unfinished_add(common_dir, &workspace.path).await? {
            crate::log!(
                "deleted what a cut-short worktree add left for {}",
                workspace.name
            );
        }
        Ok(())
    }

    /// Records the admin directory of the worktree Git created for the
    /// pending workspace when its creation, failed or cut short, did not:
    /// the one among the repository's that records the workspace's path,
    /// once it is marked as the workspace's, which refuses one another
    /// workspace claims. A creation never marks it before recording it, so
    /// one marked for any other workspace is not its own, nor one whose HEAD
    /// is not on the workspace's branch, or detached for a workspace at a
    /// commit, as a worktree someone else added at its path may be. A
    /// workspace that still has none has no worktree it can prove its own.
    pub async fn recover_git_dir(
        &self,
        workspace: &Workspace,
        common_dir: &CommonDir,
    ) -> Result<Workspace> {
        if !workspace.checkout.unborn() {
            return Ok(workspace.clone());
        }
        let common_dir = common_dir.path().await?;
        let Some(git_dir) = git::worktree::admin_dir_at(common_dir, &workspace.path).await? else {
            return Ok(workspace.clone());
        };
        if !self.created_for(workspace, &git_dir).await? {
            return Ok(workspace.clone());
        }
        self.release_stale_owner(&git_dir, worktree_id(workspace))
            .await?;
        self.record_git_dir(workspace, git_dir).await?;
        self.workspace_by_id(&workspace.id).await
    }

    /// Marked for no other workspace, with its HEAD where the creation put
    /// it.
    async fn created_for(&self, workspace: &Workspace, git_dir: &Path) -> Result<bool> {
        let marked = {
            let (workspace, git_dir) = (workspace.clone(), git_dir.to_owned());
            off_runtime::run(move || owned_marker(&workspace, &git_dir)).await?
        };
        if marked.is_some_and(|owner| owner != worktree_id(workspace).as_str()) {
            return Ok(false);
        }
        let branch = git::worktree::admin_dir_branch(git_dir).await?;
        Ok(branch.as_ref() == workspace.branch())
    }

    /// Verifies it as the one its record and marker name.
    async fn verify_worktree_identity(
        &self,
        workspace: &Workspace,
        common_dir: &CommonDir,
    ) -> Result<PathBuf> {
        let actual_git_dir = self.linked_git_dir(workspace, common_dir).await?;
        let workspace = workspace.clone();
        off_runtime::run(move || {
            verify_git_dir(&workspace, &actual_git_dir)?;
            Ok(actual_git_dir)
        })
        .await
    }

    /// Records the admin directory only after verification passes, and only
    /// when `record` is set. An error means the worktree is not proven to be
    /// this workspace's.
    pub async fn verify_and_record_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        record: bool,
    ) -> Result<VerifiedWorktree> {
        let git_dir = self.verified_git_dir(daemon, workspace).await?;
        let identity = if record {
            self.record_git_dir(workspace, git_dir).await
        } else {
            Ok(false)
        };
        Ok(VerifiedWorktree { identity })
    }

    /// Re-establishes ownership after a person confirmed the worktree is
    /// this workspace's, whatever made verification fail. It must still be a
    /// linked worktree of the recorded repository on the recorded branch,
    /// and no other workspace may own it.
    pub async fn reclaim_worktree(&self, daemon: &dyn Daemon, workspace: &Workspace) -> Result<()> {
        let common_dir = self.common_dir(daemon, workspace).await?;
        let git_dir = self.linked_git_dir(workspace, &common_dir).await?;
        match workspace.branch() {
            Some(recorded) => {
                let branch = git::head_branch(&workspace.path)
                    .await
                    .context("worktree HEAD must be on the recorded branch")?;
                ensure!(
                    branch.as_ref().map(BranchName::as_str) == Some(recorded.as_str()),
                    "worktree is not on its recorded branch {recorded}; check it out before reclaiming"
                );
            }
            None => {
                let (_, branch) = git::head_and_branch(&workspace.path).await?;
                ensure!(
                    branch.is_none(),
                    "worktree is on branch {}, but its workspace is at a commit; detach it before reclaiming",
                    branch.as_ref().map_or("", BranchName::as_str)
                );
            }
        }
        self.release_stale_owner(&git_dir, worktree_id(workspace))
            .await?;
        self.record_git_dir(workspace, git_dir).await?;
        self.verify_worktree(daemon, &self.workspace_by_id(&workspace.id).await?)
            .await
    }

    /// Refuses an admin directory another recorded workspace claims, and
    /// clears a marker naming no recorded workspace, as one a forgotten
    /// record or a reset state directory leaves.
    pub(super) async fn release_stale_owner(
        &self,
        git_dir: &Path,
        worktree: &WorktreeId,
    ) -> Result<()> {
        let workspaces = self.list_workspaces().await?;
        let git_dir = git_dir.to_owned();
        let worktree = worktree.to_owned();
        off_runtime::run(move || release_stale_marker(&git_dir, &worktree, &workspaces)).await
    }

    /// Read when first needed.
    pub async fn common_dir(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<CommonDir> {
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        Ok(CommonDir::of(&repo.path))
    }

    /// The admin directory of the linked worktree at the recorded path, of
    /// the repository whose shared Git directory is `common_dir`.
    async fn linked_git_dir(
        &self,
        workspace: &Workspace,
        common_dir: &CommonDir,
    ) -> Result<PathBuf> {
        // Verify this is still the checkout Shoal created before any
        // deletion.
        let (actual, expected) =
            tokio::join!(git::checkout_dirs(&workspace.path), common_dir.path());
        let actual = actual?;
        ensure!(
            actual.root == off_runtime::canonicalize(&workspace.path).await?,
            "workspace path no longer points to its worktree root"
        );
        let expected = expected?;
        ensure!(
            expected == actual.common_dir,
            "workspace now belongs to a different repository"
        );
        ensure!(
            actual.git_dir != actual.common_dir,
            "workspace was replaced by a main repository checkout"
        );
        Ok(actual.git_dir)
    }

    /// Marks the admin directory as this workspace's and records its
    /// location. Returns whether anything changed.
    pub async fn record_worktree_identity(&self, workspace: &Workspace) -> Result<bool> {
        let git_dir = git::git_dir(&workspace.path).await?;
        self.record_git_dir(workspace, git_dir).await
    }

    /// `git_dir` is the admin directory as the caller read it. Returns
    /// whether anything changed.
    pub async fn record_git_dir(&self, workspace: &Workspace, git_dir: PathBuf) -> Result<bool> {
        let marked = {
            let (git_dir, id) = (git_dir.clone(), worktree_id(workspace).clone());
            off_runtime::run(move || mark_git_dir(&git_dir, &id)).await?
        };
        if workspace.checkout.git_dir() == Some(git_dir.as_path()) {
            return Ok(!marked);
        }
        let id = worktree_id(workspace).clone();
        self.store
            .write(move |db| {
                crate::spaces::records::update_worktree(db, &id, |row| row.set_git_dir(git_dir));
                Ok(true)
            })
            .await
    }

    /// Rewrites each admin directory marker that names the space working
    /// in the worktree, as releases before worktrees had IDs of their own
    /// wrote it, to name the worktree, under the file access time limit.
    /// Runs at startup, before anything verifies the markers.
    pub async fn mark_worktrees_by_their_ids(&self) -> Result<()> {
        for workspace in self.list_workspaces().await? {
            let Some(git_dir) = workspace.checkout.git_dir().map(Path::to_owned) else {
                continue;
            };
            let remarked = remark_space_marker(&workspace, git_dir);
            let checked = self
                .file_access
                .checked(&self.notifications, &workspace.path, remarked);
            if let Err(error) = checked.await {
                crate::log!(
                    "owner marker of {} not rewritten: {error:#}",
                    workspace.name
                );
            }
        }
        Ok(())
    }

    /// The worktree may be missing.
    pub async fn is_registered_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<bool> {
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        let trees = git::listed_worktrees(&repo.path, git::run).await?;
        let recorded = workspace.path.clone();
        off_runtime::run(move || {
            for tree in trees {
                if matches_recorded_worktree_path(&recorded, &tree.path)? {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .await
    }

    /// A missing worktree may have been moved outside Shoal, not deleted.
    /// Only a link to another existing path needs proof, from the recorded
    /// admin directory, that the directory is the workspace's. A worktree
    /// whose creation is pending was never ready to be moved.
    pub async fn missing_worktree(&self, workspace: &Workspace) -> Result<Option<PathBuf>> {
        let Checkout::Created { git_dir, .. } = &workspace.checkout else {
            return Ok(None);
        };
        let directory = git_dir.clone();
        let workspace = workspace.clone();
        off_runtime::run(move || moved_worktree(&workspace, &directory)).await
    }
}

/// Refuses unless the owner marker makes the directory the workspace's own,
/// whatever its worktree holds.
pub async fn verify_admin_dir_owner(workspace: &Workspace, git_dir: &Path) -> Result<()> {
    let (workspace, git_dir) = (workspace.clone(), git_dir.to_owned());
    off_runtime::run(move || verify_owned(&workspace, &git_dir)).await
}

/// Refuses unless the marker of `git_dir` names the worktree of `workspace`.
fn verify_owned(workspace: &Workspace, git_dir: &Path) -> Result<()> {
    verify_marked(
        owned_marker(workspace, git_dir)?,
        worktree_id(workspace).as_str(),
    )
}

fn verify_git_dir(workspace: &Workspace, git_dir: &Path) -> Result<()> {
    verify_owned(workspace, git_dir)?;
    if let Some(expected) = workspace.checkout.git_dir() {
        ensure!(
            fs::canonicalize(expected)? == git_dir,
            "workspace path now refers to a different Git worktree"
        );
    }
    Ok(())
}

/// Refuses an admin directory another of the `workspaces` owns, and clears a
/// marker naming a worktree other than `worktree` that none of them is.
fn release_stale_marker(
    git_dir: &Path,
    worktree: &WorktreeId,
    workspaces: &[Workspace],
) -> Result<()> {
    let marked = marked_owner(git_dir)?;
    for other in workspaces {
        ensure!(
            worktree_id(other) == worktree || !claims_git_dir(other, git_dir, marked.as_deref()),
            "Git worktree is already owned by {}; restore its recorded path",
            other.name
        );
    }
    if marked.is_some_and(|owner| owner != worktree.as_str()) {
        clear_owner(git_dir)?;
    }
    Ok(())
}

/// Marks `git_dir` as the worktree's of `workspace` where its marker names
/// the space working there.
async fn remark_space_marker(workspace: &Workspace, git_dir: PathBuf) -> Result<()> {
    let workspace = workspace.clone();
    off_runtime::run(move || owned_marker(&workspace, &git_dir).map(drop)).await
}

/// Returns whether it already was.
fn mark_git_dir(git_dir: &Path, worktree: &WorktreeId) -> Result<bool> {
    let marked = marked_owner(git_dir)?.as_deref() == Some(worktree.as_str());
    if !marked {
        mark_owner(git_dir, worktree.as_str())?;
    }
    Ok(marked)
}

/// None unless the directory proves it is still the workspace's.
fn moved_worktree(workspace: &Workspace, directory: &Path) -> Result<Option<PathBuf>> {
    let destination = match fs::read_to_string(directory.join("gitdir")) {
        Ok(destination) => PathBuf::from(destination.trim_end_matches('\n')),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("read worktree ownership link"),
    };
    let path = destination.parent().context("invalid Git worktree link")?;
    if !path.try_exists()? || fs::canonicalize(path)? == workspace.path {
        return Ok(None);
    }
    // Only this workspace's admin directory proves that its worktree moved;
    // one marked for another workspace means this worktree was deleted.
    let worktree = worktree_id(workspace).as_str();
    match owned_marker(workspace, directory)? {
        Some(owner) if owner != worktree => return Ok(None),
        marked => verify_marked(marked, worktree)?,
    }
    Ok(Some(path.to_owned()))
}

#[cfg(test)]
mod tests;
