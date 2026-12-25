pub mod by_origin;

use anyhow::{Context, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::forge::repo::remote_url::{RemoteUrl, source_name};
use shoal_ids::repository_ids::RepositoryId;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub enum Selector {
    #[serde(rename = "id")]
    Id(RepositoryId),
    #[serde(untagged)]
    Value(String),
    #[serde(untagged)]
    Path {
        value: String,
        path: std::path::PathBuf,
    },
}

impl Selector {
    pub fn value(&self) -> &str {
        match self {
            Self::Id(id) => id.as_str(),
            Self::Value(value) | Self::Path { value, .. } => value,
        }
    }

    /// The path or URL a registration of the selected repository reads.
    /// Digits select a registered repository by its number alone, even
    /// where a directory has them as its name, so they name no source.
    pub fn source(&self) -> Result<&str> {
        if shoal_selectors::Kind::Repository
            .digits(self.value())
            .is_some()
        {
            bail!(
                "{} selects a repository by its number, not a path or URL to register",
                self.value()
            );
        }
        match self {
            Self::Id(id) => bail!("repository ID {id} is not a path or URL to register"),
            Self::Value(value) => Ok(value),
            Self::Path { path, .. } => path.to_str().context("repository path is not UTF-8"),
        }
    }

    pub fn path(&self) -> Option<std::path::PathBuf> {
        match self {
            Self::Value(value) if Path::new(value).is_absolute() => {
                std::fs::canonicalize(value).ok()
            }
            Self::Id(_) | Self::Value(_) => None,
            Self::Path { path, .. } => Some(path.clone()),
        }
    }
}

impl From<RepositoryId> for Selector {
    fn from(id: RepositoryId) -> Self {
        Self::Id(id)
    }
}

impl From<&RepositoryId> for Selector {
    fn from(id: &RepositoryId) -> Self {
        Self::Id(id.clone())
    }
}

impl From<String> for Selector {
    fn from(value: String) -> Self {
        Self::Value(value)
    }
}

impl From<&str> for Selector {
    fn from(value: &str) -> Self {
        value.to_owned().into()
    }
}

impl From<&String> for Selector {
    fn from(value: &String) -> Self {
        value.as_str().into()
    }
}

impl From<&Selector> for Selector {
    fn from(value: &Selector) -> Self {
        value.clone()
    }
}

pub fn directory_name(source: &str) -> String {
    let name: String = source_name(source)
        .chars()
        .take(crate::validate::MAX_NAME_LEN)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let name = name.trim_matches(['.', '-', '_']);
    if name.is_empty() {
        "repository".into()
    } else {
        name.into()
    }
}

pub fn host(source: &str) -> Option<&str> {
    RemoteUrl::parse(source).and_then(|remote| remote.host)
}

pub fn is_remote_url(source: &str) -> bool {
    RemoteUrl::parse(source).is_some_and(|remote| remote.host.is_some() && remote.path.is_some())
}

/// What matches registrations of the same repository across machines: the
/// key of its origin remote's URL, which transports and credentials don't
/// change. Machines match a repository only by the origin each recorded,
/// never by a checkout's remote read on the spot. A key comes from
/// [`Self::of`] a URL, or as is from a record or message that holds one,
/// since keying a key again can change it.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct OriginKey(String);

impl OriginKey {
    pub fn of(url: &str) -> Self {
        Self(
            RemoteUrl::parse(url)
                .map(|remote| remote.registration_key())
                .unwrap_or_else(|| url.to_owned()),
        )
    }

    /// The key a stored record or a sharing kind names, as is.
    pub fn stored(key: &str) -> Self {
        Self(key.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for OriginKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests;
