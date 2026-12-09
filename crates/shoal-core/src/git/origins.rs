//! The origins of local checkouts, which repository selection reads.
use std::path::Path;

use anyhow::Result;
use futures_util::future::BoxFuture;

use crate::repository::{OriginReader, Origins};

/// The URL of the `origin` remote of the checkout at `path`, without taking
/// its path for a URL; `None` without one.
pub async fn origin_url(path: &Path) -> Result<Option<String>> {
    super::configured_remote_url(path, "origin").await
}

/// Reads origins from each checkout's Git config.
struct FromConfig;

impl OriginReader for FromConfig {
    fn origin<'a>(&'a self, checkout: &'a Path) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(origin_url(checkout))
    }
}

/// The origins of local checkouts for one operation, read from their Git
/// config as a lookup first needs each.
pub fn origins() -> Origins {
    Origins::new(&FromConfig)
}

#[cfg(test)]
mod tests;
