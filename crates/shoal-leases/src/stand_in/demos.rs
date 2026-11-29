//! No demo.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::execution_ids::ExecutionId;

use crate::daemon::Demos;

/// No execution runs a demo.
pub(super) struct NoDemos;

impl Demos for NoDemos {
    fn runs_demo<'a>(&'a self, _: &'a ExecutionId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }
}
