use std::{fmt, str::FromStr};

use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The hub and each machine persist these keys across file moves.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
pub enum FileName {
    Config,
    Rex,
    Mode(String),
    Rule(String),
}

impl FileName {
    const CONFIG: &str = "shared.toml";
    const REX: &str = "rex.lua";
}

impl FromStr for FileName {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        match text {
            Self::CONFIG => return Ok(Self::Config),
            Self::REX => return Ok(Self::Rex),
            _ => {}
        }
        let named = |prefix: &str, kind: &str| -> Result<Option<String>> {
            let Some(name) = (text.strip_prefix(prefix)).and_then(|rest| rest.strip_suffix(".md"))
            else {
                return Ok(None);
            };
            crate::validate::name(kind, name)?;
            Ok(Some(name.to_owned()))
        };
        if let Some(name) = named("modes/", "mode")? {
            return Ok(Self::Mode(name));
        }
        if let Some(name) = named("rules/", "rule")? {
            return Ok(Self::Rule(name));
        }
        bail!(
            "a shared file is shared.toml, rex.lua, modes/<name>.md or rules/<name>.md, not {text}"
        )
    }
}

impl TryFrom<String> for FileName {
    type Error = anyhow::Error;

    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl From<FileName> for String {
    fn from(name: FileName) -> Self {
        name.to_string()
    }
}

impl fmt::Display for FileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config => f.write_str(Self::CONFIG),
            Self::Rex => f.write_str(Self::REX),
            Self::Mode(name) => write!(f, "modes/{name}.md"),
            Self::Rule(name) => write!(f, "rules/{name}.md"),
        }
    }
}

pub type Edit = super::sharing::Edit<FileName, String>;

pub type Copy = super::sharing::Copy<FileName, String>;

#[cfg(test)]
mod tests;
