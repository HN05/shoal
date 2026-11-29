//! What `shoal config` prints.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::{one_of, outputs};
use shoal_protocol::model::LocalConfigEdit;

/// An edited config file and the backup of what it replaced.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Edited {
    pub config: PathBuf,
    pub backup: Option<PathBuf>,
    pub daemon_reloaded: bool,
}

/// The reference bundled with the release.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Reference {
    pub reference: String,
}

one_of! {
    /// What `shoal config set` and `unset` print: the global or shared file
    /// they edited, or a repository's local config.
    pub enum ConfigEdit {
        Global(Edited),
        Local(LocalConfigEdit),
    }
}

outputs!(Edited, Reference);
