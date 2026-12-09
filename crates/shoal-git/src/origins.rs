use std::path::Path;

use anyhow::Result;
use futures_util::future::BoxFuture;

use crate::repository::{OriginReader, Origins};

/// A checkout's path never counts as its origin's URL.
pub async fn origin_url(path: &Path) -> Result<Option<String>> {
    super::configured_remote_url(path, "origin").await
}

struct FromConfig;

impl OriginReader for FromConfig {
    fn origin<'a>(&'a self, checkout: &'a Path) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(origin_url(checkout))
    }
}

pub fn origins() -> Origins {
    Origins::new(&FromConfig)
}

#[cfg(test)]
mod tests;
