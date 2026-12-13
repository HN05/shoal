use anyhow::Result;
use futures_util::future::BoxFuture;

use crate::daemon::GlobalConfig;

pub(super) struct Reloads;

impl GlobalConfig for Reloads {
    fn reload_config(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
