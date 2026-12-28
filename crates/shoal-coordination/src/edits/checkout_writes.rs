//! An agent that runs in its repository's checkout edits nothing there, since
//! the user and every other such agent share it.
use std::path::{Path, PathBuf};

use anyhow::Result;
use shoal_daemon_base::ownership::paths::canonical_with_missing_tail;
use shoal_protocol::edits::CheckedWrites;

use crate::{Coordination, daemon::Daemon, repository::Selector, scope::Caller};

impl Coordination {
    /// Refuses the first of the absolute `paths` in the checkout of the
    /// caller's repository. A space that has a worktree is checked too: its
    /// agent stays in the checkout until its turn ends and setup succeeds.
    pub async fn check_writes(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        paths: Vec<PathBuf>,
    ) -> Result<CheckedWrites> {
        let Some(space) = daemon.spaces().find_space(&caller.space_id).await? else {
            return Ok(CheckedWrites::default());
        };
        let Some(repository) = space.repository_id() else {
            return Ok(CheckedWrites::default());
        };
        let repository = (daemon.repositories())
            .repository(Selector::from(repository))
            .await?;
        let workspaces = daemon.spaces().list_workspaces().await?;
        let elsewhere = (workspaces.iter().map(|workspace| workspace.path.as_path()))
            .chain((space.accesses.iter()).map(|access| access.worktree.path.as_path()))
            .chain(space.tmp_dir.as_deref());
        let checkout = SharedCheckout::of(&repository.path, elsewhere)?;
        for path in paths {
            if checkout.holds(&canonical_with_missing_tail(&path)?) {
                let worktree = space.workdir.worktree();
                return Ok(CheckedWrites {
                    refused: Some(path),
                    worktree: worktree.map(|worktree| worktree.path.clone()),
                });
            }
        }
        Ok(CheckedWrites::default())
    }
}

struct SharedCheckout {
    root: PathBuf,
    /// Directories that may lie inside it without being part of it, such as
    /// a worktree Shoal made there.
    apart: Vec<PathBuf>,
}

impl SharedCheckout {
    fn of<'a>(root: &Path, apart: impl Iterator<Item = &'a Path>) -> Result<Self> {
        let root = canonical_with_missing_tail(root)?;
        let apart = apart.map(canonical_with_missing_tail);
        let apart = apart.collect::<Result<Vec<_>>>()?;
        Ok(Self {
            apart: (apart.into_iter())
                .filter(|apart| *apart != root && apart.starts_with(&root))
                .collect(),
            root,
        })
    }

    fn holds(&self, path: &Path) -> bool {
        path.starts_with(&self.root) && !self.apart.iter().any(|apart| path.starts_with(apart))
    }
}

#[cfg(test)]
mod tests;
