use crate::Spaces;
use crate::daemon::Daemon;
use crate::{
    git,
    model::Repository,
    shoal_dirs::{Contents, ShoalDir},
    store,
};
use anyhow::{Result, ensure};
use shoal_daemon_base::ownership::paths::{
    canonical_with_missing_tail, contains_protected_directory,
};
use shoal_store::State;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

impl Spaces {
    /// Resolved, so overlap checks compare real locations. Refuses any existing
    /// entry, including a dangling symlink, and a directory the daemon cannot
    /// write.
    pub(super) async fn new_workspace_path(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        from: &str,
        path: Option<PathBuf>,
    ) -> Result<PathBuf> {
        let path = match path {
            Some(path) => self.workspace_location(daemon, repo, &path).await?,
            None => {
                let directory = canonical_with_missing_tail(&repo.workspaces_dir)?;
                free_directory(&self.store.state(), &directory, from)
            }
        };
        ensure_unused(&path)?;
        shoal_daemon_base::writable::ensure_writable(&path).await?;
        Ok(path)
    }

    /// Without `from`, an explicit path may still reopen the workspace already
    /// there, so only its location is checked.
    pub(super) async fn check_new_workspace_path(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        from: Option<&str>,
        path: Option<&Path>,
    ) -> Result<()> {
        let explicit = match path {
            Some(path) => Some(self.workspace_location(daemon, repo, path).await?),
            None => None,
        };
        let Some(from) = from else {
            return Ok(());
        };
        let Some(path) = explicit else {
            let directory = canonical_with_missing_tail(&repo.workspaces_dir)?;
            return check_free_directory(|| self.store.state(), &directory, from);
        };
        ensure_unused(&path)?;
        store::ensure_path_unrecorded(&self.store.state(), &path)
    }

    pub async fn workspace_location(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        path: &Path,
    ) -> Result<PathBuf> {
        ensure!(path.is_absolute(), "workspace path must be absolute");
        let path = canonical_with_missing_tail(path)?;
        ensure!(
            !contains_protected_directory(&path, &self.paths)?,
            "workspace path contains home or Shoal state"
        );
        ensure!(
            !path.starts_with(fs::canonicalize(&self.paths.state)?),
            "workspace path is inside Shoal state"
        );
        for other in daemon.repositories().all().await? {
            ensure!(
                !overlaps(&path, &other.path),
                "workspace path overlaps repository checkout {}",
                other.path.display()
            );
            let directory = &other.workspaces_dir;
            ensure!(
                !directory.starts_with(&path)
                    && (other.id == repo.id || !path.starts_with(directory))
                    && !Contents::ALL.into_iter().any(|contents| {
                        overlaps(&path, ShoalDir::new(directory, &other.id, contents).root())
                    })
                    && !overlaps(&path, &directory.join(crate::config::repo::LOCAL_DIR)),
                "workspace path overlaps a reserved repository directory"
            );
            let trees = match git::worktrees(&other.path, git::run).await {
                Ok(trees) => trees,
                Err(_) if other.id != repo.id => continue,
                Err(error) => return Err(error),
            };
            for tree in trees {
                ensure!(
                    path == tree.path || !overlaps(&path, &tree.path),
                    "workspace path overlaps Git worktree {}",
                    tree.path.display()
                );
            }
        }
        let mut ancestor = path.parent();
        while let Some(parent) = ancestor {
            ensure!(
                !parent.join(".git").exists(),
                "workspace path is inside a Git checkout"
            );
            ancestor = parent.parent();
        }
        Ok(path)
    }
}

fn free_directory(state: &State, directory: &Path, from: &str) -> PathBuf {
    let base = shoal_protocol::space_names::directory_name(from);
    directory.join(super::availability::free_directory(state, &base))
}

/// Checks the directory a creation would choose, without the Git gate the
/// creation itself holds: another start may take that directory meanwhile. A
/// start records its directory before it creates it, so a directory that
/// exists is refused only if the latest state still has it free.
fn check_free_directory(
    latest: impl Fn() -> Arc<State>,
    directory: &Path,
    from: &str,
) -> Result<()> {
    let mut state = latest();
    loop {
        let path = free_directory(&state, directory, from);
        store::ensure_path_unrecorded(&state, &path)?;
        let unused = ensure_unused(&path);
        if unused.is_ok() {
            return Ok(());
        }
        state = latest();
        if free_directory(&state, directory, from) == path {
            return unused;
        }
    }
}

fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

fn ensure_unused(path: &Path) -> Result<()> {
    ensure!(
        path.symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        "workspace path already exists: {}",
        path.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests;
