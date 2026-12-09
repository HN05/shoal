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
            Ok(
                crate::repository::select(&repositories, selector, &shoal_git::origins())
                    .await?
                    .clone(),
            )
        })
    }

    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        let registered = shoal_store::repositories(&self.0.store.state());
        Box::pin(std::future::ready(Ok(registered)))
    }
}
