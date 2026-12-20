//! Starting the daemon's operations that work in a workspace, such as its
//! preparation, opening a PR or a merge, in a worker of their own.
use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Result, bail};
use shoal_daemon_base::callers::Caller;
use shoal_protocol::{protocol::operations::OperationSpec, space_names::SpaceSelector};

use crate::{Spaces, daemon::Daemon};

impl Spaces {
    /// The worker acts with `caller`'s scope. The scope check already
    /// narrowed a scoped caller's workspace to an ID. A preparation is
    /// recorded before its worker starts.
    pub async fn start_operation(
        &self,
        daemon: &Arc<dyn Daemon>,
        mut spec: OperationSpec,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        let unmerge = matches!(spec, OperationSpec::Unmerge { .. });
        let Some(selector) = spec.workspace_mut() else {
            bail!("{} starts with its own request", spec.kind());
        };
        let workspace = match unmerge {
            true => self.unmerge_workspace(selector).await?,
            false => self.workspace(selector).await?,
        };
        *selector = SpaceSelector::id(&workspace.id);
        match spec {
            OperationSpec::Prepare { steps, .. } => {
                (self.start_preparation(daemon, &workspace, steps, env, caller)).await
            }
            spec => {
                let unrecorded = spec.try_into()?;
                (self.operations.spawn(workspace.id, unrecorded, env, caller)).await
            }
        }
    }
}
