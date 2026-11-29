//! The seed builds, for the tests whose repositories have none.
use std::path::{Path, PathBuf};

use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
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

    fn verified_seed_worktree<'a>(
        &'a self,
        repo: &'a Repository,
        root: &'a Path,
    ) -> BoxFuture<'a, Option<PathBuf>> {
        Seeds::verified_seed_worktree(&Absent, repo, root)
    }
}
