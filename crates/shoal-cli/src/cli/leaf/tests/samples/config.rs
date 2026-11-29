//! What `shoal config` prints: edits of each config file, the effective
//! settings of each layer, the reference and installed configs.
use anyhow::Result;
use serde_json::json;

use crate::cli::leaf::tests::decoded;
use crate::client::output::config::{ConfigEdit, Reference};
use crate::client::output::daemon::{ConfigInstalled, Reloaded};
use shoal_protocol::config::options::Entry;

pub(in crate::cli::leaf::tests) fn edits() -> Result<Vec<ConfigEdit>> {
    decoded(vec![
        json!({
            "backup": "/home/user/src/repo-0/backup",
            "config": "/home/user/src/repo-0/config",
            "daemon_reloaded": true,
        }),
        json!({
            "backup": "/home/user/src/repo-1/backup",
            "config": "/home/user/src/repo-1/config",
        }),
    ])
}

pub(in crate::cli::leaf::tests) fn entries() -> Result<Vec<Vec<Entry>>> {
    decoded(vec![json!([
        {
            "file": "/home/user/src/repo-0/file",
            "key": "key 0",
            "layer": "built_in_default",
            "value": "value 0",
        },
        {"key": "key 1", "layer": "shared_config", "value": "value 1"},
        {
            "file": "/home/user/src/repo-2/file",
            "key": "key 2",
            "layer": "global_config",
            "value": "value 2",
        },
        {"key": "key 3", "layer": "worktree_file", "value": "value 3"},
        {
            "file": "/home/user/src/repo-4/file",
            "key": "key 4",
            "layer": "local_config",
            "value": "value 4",
        },
    ])])
}

pub(in crate::cli::leaf::tests) fn reference() -> Result<Vec<Reference>> {
    decoded(vec![json!({"reference": "reference 0"})])
}

pub(in crate::cli::leaf::tests) fn installed() -> Result<Vec<ConfigInstalled>> {
    decoded(vec![json!({
        "backup": "/home/user/src/repo-0/backup",
        "config": "/home/user/src/repo-0/config",
        "daemon_reloaded": true,
        "name": "fix-login",
    })])
}

pub(in crate::cli::leaf::tests) fn reloaded() -> Result<Vec<Reloaded>> {
    decoded(vec![json!({"reloaded": true})])
}
