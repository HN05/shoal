//! The seed builds, for the tests whose repositories have none.
use std::path::{Path, PathBuf};

use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{Repository, Workspace};

use crate::config::Effective;
use crate::daemon::Seeds;

/// Repositories without a seed build.
pub(crate) struct Unseeded;

impl Seeds for Unseeded {
    fn apply_seed<'a>(
        &'a self,
        _: &'a Repository,
        _: &'a Workspace,
        _: &'a Effective,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn destroy_seed_outputs<'a>(&'a self, _: &'a Workspace) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn stop_seed_wait(&self, _: &SpaceId) {}

    fn verified_seed_worktree<'a>(
        &'a self,
        repo: &'a Repository,
        root: &'a Path,
    ) -> BoxFuture<'a, Option<PathBuf>> {
        Seeds::verified_seed_worktree(&Absent, repo, root)
    }
}

#[derive(Clone, Default)]
pub(crate) struct Paused {
    pub(crate) entered: std::sync::Arc<tokio::sync::Notify>,
    pub(crate) finish: std::sync::Arc<tokio::sync::Notify>,
    pub(crate) stopped: std::sync::Arc<std::sync::Mutex<Vec<SpaceId>>>,
}

impl Seeds for Paused {
    fn apply_seed<'a>(
        &'a self,
        _: &'a Repository,
        _: &'a Workspace,
        _: &'a Effective,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.entered.notify_one();
            self.finish.notified().await;
        })
    }

    fn destroy_seed_outputs<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, ()> {
        Unseeded.destroy_seed_outputs(workspace)
    }

    fn stop_seed_wait(&self, id: &SpaceId) {
        self.stopped.lock().unwrap().push(id.clone());
    }

    fn verified_seed_worktree<'a>(
        &'a self,
        repo: &'a Repository,
        root: &'a Path,
    ) -> BoxFuture<'a, Option<PathBuf>> {
        Unseeded.verified_seed_worktree(repo, root)
    }
}
