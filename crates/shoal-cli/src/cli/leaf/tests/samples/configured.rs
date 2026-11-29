//! What `shoal run` lists: the configured commands of each layer.
use anyhow::Result;
use serde_json::json;

use crate::cli::leaf::tests::decoded;
use crate::client::output::configured::CommandDefinition;

pub(in crate::cli::leaf::tests) fn definitions() -> Result<Vec<Vec<CommandDefinition>>> {
    decoded(vec![json!([
        {
            "argv": ["argv 0"],
            "layer": "built_in_default",
            "name": "fix-login",
        },
        {"argv": ["argv 1"], "layer": "shared_config", "name": "laptop"},
        {"argv": ["argv 2"], "layer": "global_config", "name": "Plan"},
        {"argv": ["argv 3"], "layer": "worktree_file", "name": "fix-login"},
        {"argv": ["argv 4"], "layer": "local_config", "name": "laptop"},
    ])])
}
