//! What `shoal cleanup` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::outputs;
use shoal_protocol::{cleanup::ManualCleanup, model::KeptBranch};

/// What a cleanup removed, or would remove in a dry run.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Report {
    #[serde(flatten)]
    pub cleanup: ManualCleanup,
    /// Kept branches: those a dry run lists, or those deleted.
    pub branches: Vec<KeptBranch>,
}

outputs!(Report);
