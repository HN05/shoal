//! The demos spaces run, for the tests that run none.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::Demos;

/// Spaces that run no demo.
pub(crate) struct Unrun;

impl Demos for Unrun {
    fn stop_demos<'a>(
        &'a self,
        _: &'a SpaceSelector,
        _: Option<String>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
