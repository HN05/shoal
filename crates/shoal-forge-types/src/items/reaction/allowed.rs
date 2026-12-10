use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Every forge with reactions allows these by default.
const GITHUB: [&str; 8] = [
    "+1", "-1", "laugh", "hooray", "confused", "heart", "rocket", "eyes",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AllowedReactions {
    pub names: Vec<String>,
    pub accepts_other_names: bool,
}

impl AllowedReactions {
    pub fn github(accepts_other_names: bool) -> Self {
        Self {
            names: GITHUB.map(str::to_owned).to_vec(),
            accepts_other_names,
        }
    }

    /// Forgejo reports an empty list as `null`.
    pub fn only(list: &Value) -> Result<Self> {
        let names = match list {
            Value::Null => Vec::new(),
            list => serde_json::from_value(list.clone()).context("read the allowed reactions")?,
        };
        Ok(Self {
            names,
            accepts_other_names: false,
        })
    }
}
