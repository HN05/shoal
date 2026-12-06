//! The `[runner]` section: the CI runner the machine hosts.
use crate::config::options::Options;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Deserialize, Serialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Runner)]
pub struct RunnerConfig {
    #[option(default = false)]
    pub enabled: Option<bool>,
    #[option(default = vec!["shoal".into(), OS.into(), format!("{OS}-{ARCH}")])]
    pub labels: Option<Vec<String>>,
    pub permit: Option<String>,
}

/// The placeholder a label holds for the host's system, such as `linux`.
const OS: &str = "{os}";
/// The placeholder a label holds for the host's architecture, such as `arm64`.
const ARCH: &str = "{arch}";

impl RunnerConfig {
    pub(super) fn validate(&self) -> Result<()> {
        let Some(labels) = &self.labels else {
            return Ok(());
        };
        ensure!(
            !labels.is_empty(),
            "runner.labels needs a label; `runner.enabled = false` turns the runner off"
        );
        for label in labels {
            let plain = label.replace(OS, "").replace(ARCH, "");
            ensure!(
                !label.is_empty()
                    && !plain
                        .chars()
                        .any(|c| c.is_whitespace() || matches!(c, ',' | ':' | '{' | '}')),
                "runner.labels entries must be non-empty, without spaces, commas, colons \
                 or placeholders besides {OS} and {ARCH}: {label:?}"
            );
        }
        Ok(())
    }
}

/// The `runs-on` labels a runner registers for `configured` on a host of
/// system `os` and architecture `arch`: each label with its placeholders
/// filled in, once.
pub fn runner_labels(configured: &[String], os: &str, arch: &str) -> Vec<String> {
    let mut labels = Vec::new();
    for label in configured {
        let label = label.replace(OS, os).replace(ARCH, arch);
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    labels
}

#[cfg(test)]
mod tests;
