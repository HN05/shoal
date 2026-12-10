use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::priority::Prioritized;

use crate::output::{batch::Failure, one_of};

one_of! {
    pub enum Priority {
        Space(Prioritized),
        Spaces(PrioritizedSpaces),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrioritizedSpaces {
    pub set: Vec<Prioritized>,
    pub failed: Vec<Failure>,
}
