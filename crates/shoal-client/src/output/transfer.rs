use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::{one_of, restore::Reopened};
use shoal_protocol::transfer::{DeferredMove, MoveReport};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ImportFailure {
    pub file: PathBuf,
    pub error: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Imports {
    pub imported: Vec<Reopened>,
    pub failed: Vec<ImportFailure>,
}

one_of! {
    pub enum Move {
        Moved(MoveReport),
        Deferred(DeferredMove),
    }
}
