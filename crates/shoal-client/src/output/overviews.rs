use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_protocol::{model::Workspace, resources::Overview};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WorkspaceOverview {
    pub workspace: Workspace,
    #[serde(flatten)]
    pub overview: Overview,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum WorkspaceOverviewResult<T> {
    Ready(T),
    Failed {
        workspace: Box<Workspace>,
        error: String,
    },
}
