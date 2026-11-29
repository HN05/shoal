//! The environments of the workspace's processes.
use std::collections::BTreeMap;
use std::ffi::OsString;

use anyhow::Result;
use futures_util::future::BoxFuture;

use super::Recorded;
use crate::config::Effective;
use crate::daemon::Environments;
use crate::model::Workspace;

impl Environments for Recorded {
    fn environment<'a>(
        &'a self,
        _workspace: &'a Workspace,
        _settings: &'a Effective,
    ) -> BoxFuture<'a, Result<BTreeMap<String, OsString>>> {
        Box::pin(async { Ok(BTreeMap::new()) })
    }
}
