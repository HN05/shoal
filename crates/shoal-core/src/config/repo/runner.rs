use crate::config::options::Options;

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Deserialize, Serialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Runner)]
pub struct RunnerConfig {
    #[option(default = false)]
    pub enabled: Option<bool>,
    #[option(default = vec!["shoal".into(), OS.into(), format!("{OS}-{ARCH}"), CONTAINER_LABEL.into()])]
    pub labels: Option<Vec<String>>,
    pub permit: Option<String>,
    #[option(default = DEFAULT_IMAGE.to_owned())]
    pub default_image: Option<String>,
}

const OS: &str = "{os}";
const ARCH: &str = "{arch}";

pub use shoal_protocol::model::CONTAINER_LABEL;

/// The image forgejo-runner's own default label runs a job in, whose Node
/// the JavaScript actions need.
const DEFAULT_IMAGE: &str = "data.forgejo.org/oci/node:lts";

impl RunnerConfig {
    pub(super) fn validate(&self) -> Result<()> {
        if let Some(image) = &self.default_image {
            crate::config_error::ensure(
                "runner.default_image",
                !image.is_empty() && !image.chars().any(char::is_whitespace),
                format_args!("runner.default_image must name an image, without spaces: {image:?}"),
            )?;
        }
        let Some(labels) = &self.labels else {
            return Ok(());
        };
        crate::config_error::ensure(
            "runner.labels",
            !labels.is_empty(),
            format_args!(
                "runner.labels needs a label; `runner.enabled = false` turns the runner off"
            ),
        )?;
        for label in labels {
            let plain = label.replace(OS, "").replace(ARCH, "");
            crate::config_error::ensure(
                "runner.labels",
                !label.is_empty()
                    && !plain
                        .chars()
                        .any(|c| c.is_whitespace() || matches!(c, ',' | ':' | '{' | '}')),
                format_args!(
                    "runner.labels entries must be non-empty, without spaces, commas, colons \
                 or placeholders besides {OS} and {ARCH}: {label:?}"
                ),
            )?;
        }
        Ok(())
    }
}

/// The labels `configured` names on a host of `os` and `arch`, without
/// [`CONTAINER_LABEL`] where the host runs no containers.
pub fn runner_labels(configured: &[String], os: &str, arch: &str, containers: bool) -> Vec<String> {
    let mut labels = Vec::new();
    let taken = |label: &&String| containers || label.as_str() != CONTAINER_LABEL;
    for label in configured.iter().filter(taken) {
        let label = label.replace(OS, os).replace(ARCH, arch);
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    labels
}

#[cfg(test)]
mod tests;
