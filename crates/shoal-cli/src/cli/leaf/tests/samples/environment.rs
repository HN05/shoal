//! A space's exported environment, and a revoked scope.
use crate::client::output::spaces::Environment;
use anyhow::Result;
use serde_json::json;

use crate::cli::leaf::tests::decoded;

pub(in crate::cli::leaf::tests) fn exported() -> Result<Vec<Environment>> {
    decoded(vec![
        json!({
            "PATH": "/home/user/.local/bin:/usr/bin",
            "SHOAL_SCOPE_TOKEN": "scope-token",
            "SHOAL_WORKSPACE": "fix-login",
        }),
        json!({"revoked": true}),
    ])
}
