use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where this release's Lua library is: its runtime directory, which holds
/// the modules below `lua`, and the `package.path` entries that load them.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct LuaPath {
    pub path: std::path::PathBuf,
    pub package_path: String,
}
