use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::starts::Started;
use shoal_protocol::model::Workspace;

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Child {
    #[serde(flatten)]
    pub workspace: Workspace,
}

crate::output::one_of! {
    pub enum Created {
        Child(Child),
        Started(Started),
    }
}
