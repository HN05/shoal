//! What `shoal create` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::outputs;
use shoal_protocol::model::Workspace;

/// The ready child.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Child {
    #[serde(flatten)]
    pub workspace: Workspace,
}

outputs!(Child);
