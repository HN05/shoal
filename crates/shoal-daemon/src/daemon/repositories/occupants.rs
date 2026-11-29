//! The subsystems that work in a repository's directories or keep files
//! there, which its removal stops or deletes.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_repositories::daemon::{
    Gate, ImportedSessions, Imports, Links, Reviews, Runner, SpaceFiles,
};

use crate::{daemon::manager::Manager, model::Repository, shoal_dirs::ShoalDir};

impl Reviews for Manager {
    fn ensure_no_reviews_in<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.reviews.ensure_none_in(self, id))
    }

    fn stop_reviews<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, ()> {
        Box::pin(self.reviews.stop_in_repository(self, id))
    }

    fn ensure_no_review_runs_left<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.reviews.ensure_no_runs_left(self, id))
    }
}

impl Imports for Manager {
    fn ensure_no_import_in(&self, imports: ShoalDir) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.spaces.ensure_no_import_in(imports))
    }
}

impl Gate for Manager {
    fn ensure_no_gate_runs_in<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.reviews.ensure_no_gate_runs_in(self, id))
    }
}

impl Runner for Manager {
    fn delete_runner_of_removed<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.runner.delete_runner_of_removed(repo))
    }
}

impl Links for Manager {
    fn delete_proposal_files<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.links.delete_proposal_files(repo))
    }
}

impl ImportedSessions for Manager {
    fn remove_imported_sessions<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>> {
        Box::pin(super::super::imported_sessions::remove_imported_sessions(
            repo,
        ))
    }
}

impl SpaceFiles for Manager {
    fn delete_repository_fetched<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.delete_repository_fetched(repo))
    }

    fn delete_repository_files<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.delete_repository_files(repo))
    }
}
