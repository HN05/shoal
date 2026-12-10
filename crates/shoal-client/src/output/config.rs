use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::one_of;
use shoal_protocol::model::LocalConfigEdit;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Edited {
    pub config: PathBuf,
    pub backup: Option<PathBuf>,
    pub daemon_reloaded: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Reference {
    pub reference: String,
}

one_of! {
    pub enum ConfigEdit {
        Global(Edited),
        Local(LocalConfigEdit),
    }
}
