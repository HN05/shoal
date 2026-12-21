use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::model::Repository;

use crate::daemon::ImportedSessions;

pub(super) struct NoSessions;

impl ImportedSessions for NoSessions {
    fn remove_imported_sessions<'a>(&'a self, _: &'a Repository) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
