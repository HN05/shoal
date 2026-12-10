use crate::config::options::Options;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Default, Clone, Serialize, Deserialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Ci)]
pub struct CiConfig {
    #[option(default = false)]
    pub cancel_on_conflict: Option<bool>,
    #[option(default = false)]
    pub cancel_superseded: Option<bool>,
    /// The CI check each configured command attests, by the command's name.
    #[option(named)]
    pub attest: BTreeMap<String, String>,
}

impl CiConfig {
    pub(crate) fn validate(&self) -> Result<()> {
        for (command, check) in &self.attest {
            crate::validate::lowercase_name("command", command)
                .with_context(|| format!("invalid ci.attest command: {command}"))?;
            crate::validate::lowercase_name("CI check", check)
                .with_context(|| format!("invalid ci.attest check of {command}: {check}"))?;
        }
        Ok(())
    }
}
