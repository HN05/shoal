//! The repositories the fixture registers.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::model::Repository;

use super::Recorded;
use crate::{daemon::Repositories, repository::Selector};

impl Repositories for Recorded {
    fn repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>> {
        Box::pin(async move {
            let repositories = self.repositories().await?;
            Ok(crate::repository::select(&repositories, selector)
                .await?
                .clone())
        })
    }

    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        Box::pin(self.0.store.read(|db| {
            Ok(db
                .prepare(&format!(
                    "SELECT {} FROM repositories",
                    shoal_store::REPOSITORY_COLUMNS
                ))?
                .query_map([], shoal_store::repository)?
                .collect::<rusqlite::Result<_>>()?)
        }))
    }
}
