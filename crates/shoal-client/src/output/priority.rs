//! What `shoal priority` prints of the spaces whose priority it set.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::priority::Prioritized;

use crate::output::{batch::Failure, one_of};

one_of! {
    /// What `shoal priority` prints: the space it set, or with
    /// `--recursive` each space it set and those it failed on.
    pub enum Priority {
        Space(Prioritized),
        Spaces(PrioritizedSpaces),
    }
}

/// The spaces `shoal priority --recursive` set, the space named first and
/// each other after the space above it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrioritizedSpaces {
    pub set: Vec<Prioritized>,
    pub failed: Vec<Failure>,
}
