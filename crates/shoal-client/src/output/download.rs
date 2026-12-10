use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Written {
    pub path: std::path::PathBuf,
    pub bytes: usize,
    pub content_type: Option<String>,
}
