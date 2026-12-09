use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::files::NewFile;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Done {
    pub cleanup: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub integrated: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_demos: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<NewFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

impl Done {
    pub fn check(&self) -> Result<()> {
        crate::files::check_results(&self.results)?;
        if let Some(summary) = &self.summary {
            crate::validate::message(summary).context("invalid summary")?;
        }
        Ok(())
    }
}
