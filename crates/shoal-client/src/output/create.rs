//! What `shoal create` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::{outputs, starts::Started};
use shoal_protocol::model::Workspace;

/// The ready child.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Child {
    #[serde(flatten)]
    pub workspace: Workspace,
}

crate::output::one_of! {
    /// What `shoal create` prints: the ready child, or the start of the
    /// agent its creation launched there.
    pub enum Created {
        Child(Child),
        Started(Started),
    }
}

outputs!(Child);
