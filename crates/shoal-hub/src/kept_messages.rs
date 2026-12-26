use anyhow::{Context as _, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

pub(crate) const RELEASE: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    release: Option<String>,
    message: Value,
}

pub fn keep<T: Serialize>(message: &T) -> Result<Kept> {
    Ok(Kept {
        release: Some(RELEASE.to_owned()),
        message: serde_json::to_value(message)?,
    })
}

pub fn take<T: DeserializeOwned>(kept: &Kept) -> Result<T> {
    match kept.release.as_deref() {
        Some(RELEASE) => {
            serde_json::from_value(kept.message.clone()).context("a kept link message")
        }
        Some(other) => bail!("Shoal {other} wrote it, and this is Shoal {RELEASE}"),
        None => bail!("a release before Shoal recorded releases wrote it"),
    }
}

#[cfg(test)]
pub fn kept_by<T: Serialize>(release: Option<&str>, message: &T) -> Kept {
    Kept {
        release: release.map(str::to_owned),
        message: serde_json::to_value(message).unwrap(),
    }
}

/// `kept` as an earlier release wrote it.
#[cfg(test)]
pub fn aged(kept: &Kept) -> Kept {
    Kept {
        release: Some("0.1.0".to_owned()),
        ..kept.clone()
    }
}

#[cfg(test)]
mod tests;
