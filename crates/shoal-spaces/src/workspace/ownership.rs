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
use shoal_store::workspace_records::WorkspaceKind;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Only the marker proves ownership. A recorded path alone keeps a directory
/// from passing to another workspace without a reclaim at it.
pub fn claims_git_dir(workspace: &Workspace, git_dir: &Path, marker: Option<&str>) -> bool {
    marker.is_some_and(|marker| names_worktree(workspace, marker))
        || records_git_dir(workspace, git_dir)
}

/// A marker naming the space working there is what releases before worktrees
/// had IDs of their own wrote, until something rewrites it (#5715).
fn names_worktree(workspace: &Workspace, marker: &str) -> bool {
    marker == worktree_id(workspace).as_str() || marker == workspace.id.as_str()
}

/// The startup step could not rewrite the marker on a volume mounted later or
/// in a worktree a cut-off repository move took away.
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

fn worktree_id(workspace: &Workspace) -> &WorktreeId {
    &workspace.repository.worktree.id
}

fn records_git_dir(workspace: &Workspace, git_dir: &Path) -> bool {
    let real = fs::canonicalize(git_dir).ok();
    workspace.checkout.git_dir().is_some_and(|recorded| {
        match (real.as_ref(), fs::canonicalize(recorded).ok()) {
            (Some(real), Some(recorded)) => recorded == *real,
            _ => recorded == git_dir,
        }
    })
}

/// Read when a verification first needs it and kept for the rest of one
/// operation, which verifies its worktree's own directories afresh each time.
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
    /// A failure leaves the existing record and marker, which verification just
    /// accepted.
    pub identity: Result<bool>,
}

impl Spaces {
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
        let workspace = self.reread(&workspace).await?;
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

    pub async fn verify_worktree(&self, daemon: &dyn Daemon, workspace: &Workspace) -> Result<()> {
        self.verified_git_dir(daemon, workspace).await.map(drop)
    }

    pub async fn verified_git_dir(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<PathBuf> {
        let common_dir = (self.common_dir(daemon, workspace).await)
            .map_err(|error| Refusal::wrap(Reason::NotReady, error))?;
        self.verify_worktree_against(workspace, &common_dir).await
    }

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

    /// Otherwise what a workspace that recorded no admin directory holds at its
    /// path is the user's to delete.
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

    /// Git marks an add as under way until its checkout finishes. Deleting what
    /// a cut-short add left for a workspace without a recorded admin directory
    /// lets its creation add the worktree again.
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

    /// A creation never marks the admin directory before recording it, so one
    /// marked for any other workspace is not its own, nor one whose HEAD is not
    /// on the workspace's branch, or detached for a workspace at a commit, as a
    /// worktree someone else added at its path may be.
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
        self.reread(workspace).await
    }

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

    /// An error means the worktree is not proven to be this workspace's.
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

    /// A person confirmed the worktree is this workspace's, whatever made
    /// verification fail. It must still be a linked worktree of the recorded
    /// repository on the recorded branch, and no other workspace may own it.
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
        self.verify_worktree(daemon, &self.reread(workspace).await?)
            .await
    }

    /// Refuses an admin directory another recorded workspace claims, or
    /// whose marker names another recorded worktree, held or worked in, and
    /// clears a marker naming no recorded worktree, as one a forgotten
    /// record or a reset state directory leaves.
    pub(super) async fn release_stale_owner(
        &self,
        git_dir: &Path,
        worktree: &WorktreeId,
    ) -> Result<()> {
        let workspaces = self.list_workspaces().await?;
        let recorded: Vec<WorktreeId> = (self.store.state().all::<WorkspaceKind>())
            .map(|row| row.id.clone())
            .collect();
        let git_dir = git_dir.to_owned();
        let worktree = worktree.to_owned();
        let known = (workspaces, recorded);
        off_runtime::run(move || release_stale_marker(&git_dir, &worktree, &known)).await
    }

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

    pub async fn record_worktree_identity(&self, workspace: &Workspace) -> Result<bool> {
        let git_dir = git::git_dir(&workspace.path).await?;
        self.record_git_dir(workspace, git_dir).await
    }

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

    /// A missing worktree may have been moved outside Shoal, not deleted. Only
    /// a link to another existing path needs proof, from the recorded admin
    /// directory, that the directory is the workspace's.
    pub async fn missing_worktree(&self, workspace: &Workspace) -> Result<Option<PathBuf>> {
        let Checkout::Created { git_dir, .. } = &workspace.checkout else {
            return Ok(None);
        };
        let directory = git_dir.clone();
        let workspace = workspace.clone();
        off_runtime::run(move || moved_worktree(&workspace, &directory)).await
    }
}

pub async fn verify_admin_dir_owner(workspace: &Workspace, git_dir: &Path) -> Result<()> {
    let (workspace, git_dir) = (workspace.clone(), git_dir.to_owned());
    off_runtime::run(move || verify_owned(&workspace, &git_dir)).await
}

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

fn release_stale_marker(
    git_dir: &Path,
    worktree: &WorktreeId,
    (workspaces, recorded): &(Vec<Workspace>, Vec<WorktreeId>),
) -> Result<()> {
    let marked = marked_owner(git_dir)?;
    for other in workspaces {
        ensure!(
            worktree_id(other) == worktree || !claims_git_dir(other, git_dir, marked.as_deref()),
            "Git worktree is already owned by {}; restore its recorded path",
            other.name
        );
    }
    let Some(owner) = marked.filter(|owner| owner != worktree.as_str()) else {
        return Ok(());
    };
    ensure!(
        !recorded.iter().any(|id| id.as_str() == owner),
        "Git worktree is already Shoal's worktree {owner}; restore its recorded path"
    );
    clear_owner(git_dir)
}

async fn remark_space_marker(workspace: &Workspace, git_dir: PathBuf) -> Result<()> {
    let workspace = workspace.clone();
    off_runtime::run(move || owned_marker(&workspace, &git_dir).map(drop)).await
}

fn mark_git_dir(git_dir: &Path, worktree: &WorktreeId) -> Result<bool> {
    let marked = marked_owner(git_dir)?.as_deref() == Some(worktree.as_str());
    if !marked {
        mark_owner(git_dir, worktree.as_str())?;
    }
    Ok(marked)
}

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
