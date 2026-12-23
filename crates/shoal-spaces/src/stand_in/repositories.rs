use std::path::{Path, PathBuf};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_daemon_base::gates;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::cleanup::Emptying;
use shoal_protocol::model::Repository;

use crate::daemon::Repositories;
use crate::repository::Selector;
use crate::stand_in::Recorded;

impl Repositories for Recorded {
    fn ensure_available<'a>(&'a self, _: &'a RepositoryId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn empty_caches<'a>(
        &'a self,
        repo: &'a Repository,
        dry_run: bool,
    ) -> BoxFuture<'a, Result<Option<Emptying>>> {
        Repositories::empty_caches(&Absent, repo, dry_run)
    }

    fn lock_repository(
        &self,
        selector: Selector,
    ) -> BoxFuture<'_, Result<(Repository, gates::Gate)>> {
        Box::pin(async move {
            let repository = self.find_repository(selector).await?;
            let guard = self.gates.lock_git(&repository.id).await;
            Ok((repository, guard))
        })
    }

    fn prepare_chat_root(&self) -> BoxFuture<'_, Result<PathBuf>> {
        Repositories::prepare_chat_root(&Absent)
    }

    fn register_repository(
        &self,
        source: Selector,
        _: Option<String>,
        _: Option<PathBuf>,
    ) -> BoxFuture<'_, Result<Repository>> {
        Box::pin(async move {
            match source {
                Selector::Path { path, .. } => self.register(&path).await,
                Selector::Value(value) if Path::new(&value).is_dir() => {
                    self.register(Path::new(&value)).await
                }
                other => self.find_repository(other).await,
            }
        })
    }

    fn tracked_config<'a>(&'a self, repository: &'a Repository) -> BoxFuture<'a, Result<String>> {
        Repositories::tracked_config(&Absent, repository)
    }

    fn repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>> {
        Box::pin(self.find_repository(selector))
    }

    fn all(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        Box::pin(std::future::ready(Ok(shoal_store::repositories(
            &self.store.state(),
        ))))
    }

    fn record_origin<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Err(error) = Recorded::record_origin(self, id).await {
                panic!("the stand-in records the origin of {id}: {error:#}");
            }
        })
    }
}
