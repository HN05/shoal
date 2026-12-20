use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::protocol::operations::OperationSpec;

use super::Operations;
use crate::callers::Caller;

pub struct Unrecorded(OperationSpec);

impl TryFrom<OperationSpec> for Unrecorded {
    type Error = anyhow::Error;

    fn try_from(spec: OperationSpec) -> Result<Self> {
        match spec {
            OperationSpec::Merge { .. } => Ok(Self(spec)),
            OperationSpec::Prepare { .. }
            | OperationSpec::Unmerge { .. }
            | OperationSpec::OpenPull { .. }
            | OperationSpec::Push { .. }
            | OperationSpec::Move { .. }
            | OperationSpec::FinishMove { .. }
            | OperationSpec::Revert { .. } => {
                bail!("{} requires a committed worker record", spec.kind())
            }
        }
    }
}

impl Operations {
    /// The general start path accepts only operations that need no record.
    ///
    /// ```compile_fail,E0308
    /// # use shoal_daemon_base::{callers::Caller, operations::Operations};
    /// # use shoal_protocol::protocol::operations::OperationSpec;
    /// # use shoal_ids::space_ids::SpaceId;
    /// # async fn bypass(operations: &std::sync::Arc<Operations>, space: SpaceId) {
    /// let spec = OperationSpec::Revert { revert: 1 };
    /// operations.spawn(space, spec, None, Caller::root()).await.unwrap();
    /// # }
    /// ```
    pub async fn spawn(
        self: &Arc<Self>,
        workspace: SpaceId,
        Unrecorded(spec): Unrecorded,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        self.reserve(workspace, spec.kind(), caller)
            .start(spec, env)
            .await
    }
}
