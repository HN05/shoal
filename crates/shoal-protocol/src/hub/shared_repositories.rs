use std::{fmt, str::FromStr};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct Origin(String);

impl Origin {
    pub fn of(url: &str) -> Self {
        Self(crate::repository::url_key(url))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Origin {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        Ok(Self(text.to_owned()))
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SharedRepository {
    pub url: String,
    pub name: String,
}

pub type Edit = super::sharing::Edit<Origin, SharedRepository>;

pub type Copy = super::sharing::Copy<Origin, SharedRepository>;

pub type ConfigEdit = super::sharing::Edit<Origin, String>;

pub type ConfigCopy = super::sharing::Copy<Origin, String>;
