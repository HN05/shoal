//! No import of a package of spaces.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::shoal_dirs::ShoalDir;

use crate::daemon::Imports;

/// No import reads a package.
pub(super) struct NoImports;

impl Imports for NoImports {
    fn ensure_no_import_in(&self, _: ShoalDir) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
