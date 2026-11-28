//! What commands that report on every workspace print, such as `shoal
//! leases` without a workspace.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::{Output, outputs};
use shoal_protocol::{model::Workspace, resources::Overview};

/// A workspace's resource leases.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WorkspaceOverview {
    pub workspace: Workspace,
    #[serde(flatten)]
    pub overview: Overview,
}

outputs!(WorkspaceOverview);

/// One workspace's report, or why it could not be made.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum WorkspaceOverviewResult<T> {
    Ready(T),
    Failed {
        workspace: Box<Workspace>,
        error: String,
    },
}

impl<T: Output> Output for WorkspaceOverviewResult<T> {
    type Owned = WorkspaceOverviewResult<T::Owned>;
}
