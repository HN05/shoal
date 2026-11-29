//! The repository's local config, which keeps its false positives.
use std::path::PathBuf;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;

use super::Recorded;
use crate::daemon::LocalConfig;

impl LocalConfig for Recorded {
    fn false_positives_path<'a>(
        &'a self,
        _id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>> {
        let path = crate::config::repo::false_positives_path(&self.repository.workspaces_dir);
        Box::pin(async move { Ok(Some(path)) })
    }

    fn writable_false_positives_path<'a>(
        &'a self,
        _id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<PathBuf>> {
        let path = crate::config::repo::false_positives_path(&self.repository.workspaces_dir);
        Box::pin(async move { Ok(path) })
    }
}
