use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Identified, uses::LabelUses};

/// What deleting a label would remove, as Shoal read it. Deleting it
/// reads both again and refuses when either differs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeletionPlan {
    pub label: Identified,
    pub uses: LabelUses,
}
