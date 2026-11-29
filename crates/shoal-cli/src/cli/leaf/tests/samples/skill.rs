//! What `shoal skill` prints: the skill, and the files an install wrote
//! or kept.
use anyhow::Result;
use serde_json::json;

use crate::cli::leaf::tests::decoded;
use crate::client::output::skill::{Installed, Skill};

pub(in crate::cli::leaf::tests) fn skills() -> Result<Vec<Skill>> {
    decoded(vec![json!({"name": "fix-login", "skill": "skill 0"})])
}

pub(in crate::cli::leaf::tests) fn installed() -> Result<Vec<Installed>> {
    decoded(vec![json!({
        "installed": [
            {
                "agents": ["agents 0"],
                "path": "/home/user/src/repo-0/path",
                "skill": "skill 0",
            },
        ],
        "kept": [
            {
                "agents": ["agents 0"],
                "path": "/home/user/src/repo-0/path",
                "skill": "skill 0",
            },
        ],
    })])
}
