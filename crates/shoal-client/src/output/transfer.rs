//! What `shoal move` and the imports of its packages print.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::{one_of, outputs, restore::Reopened};
use shoal_protocol::transfer::{DeferredMove, ImportedMove, MoveReport};

/// A package an import of several could not import.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ImportFailure {
    pub file: PathBuf,
    pub error: String,
}

/// The spaces an import of several continued.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Imports {
    pub imported: Vec<Reopened>,
    pub failed: Vec<ImportFailure>,
}

one_of! {
    /// What `shoal move` prints: what the move did, or that it starts once
    /// the agent's turn ends.
    pub enum Move {
        Moved(MoveReport),
        Deferred(DeferredMove),
    }
}

outputs!(DeferredMove, Imports, ImportedMove, MoveReport);
