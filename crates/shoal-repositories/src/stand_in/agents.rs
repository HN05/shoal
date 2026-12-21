use std::path::PathBuf;

use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_protocol::model::Repository;

use crate::daemon::Agents;

pub(super) struct Untrusted;

impl Agents for Untrusted {
    fn trust_removed<'a>(&'a self, _: &'a Repository, _: Vec<PathBuf>) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    fn trust_moved<'a>(
        &'a self,
        _: &'a Repository,
        _: Vec<(PathBuf, PathBuf)>,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn forget_agent_environments<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, ()> {
        Absent.forget_agent_environments(repo)
    }
}
