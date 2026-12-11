use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where Shoal's Python package is: the directory a search path names to
/// import it.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct PythonPath {
    pub path: std::path::PathBuf,
}
