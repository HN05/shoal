use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Kind, Refusal};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Current {
    Innermost,
    Parent,
    Space,
    Repository,
    Machine,
    Pr,
}

impl Current {
    const MARK: &str = ".";
    const PARENT: &str = "..";
    pub fn parse(text: &str) -> Option<Result<Self, Refusal>> {
        if text == Self::PARENT {
            return Some(Ok(Self::Parent));
        }
        let letters = text.strip_suffix(Self::MARK)?;
        if letters.is_empty() {
            return Some(Ok(Self::Innermost));
        }
        if !letters.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return Some(Err(Refusal::Malformed(text.to_owned())));
        }
        Some(Self::of_prefix(text, letters))
    }

    fn of_prefix(text: &str, letters: &str) -> Result<Self, Refusal> {
        let Some(kind) = Kind::of_prefix(letters) else {
            let lower = letters.to_ascii_lowercase();
            return Err(
                match Kind::of_prefix(&lower).or_else(|| Kind::spelt_out(&lower)) {
                    Some(kind) => Refusal::Spelling {
                        text: text.to_owned(),
                        right: format!("{}{}", kind.prefix(), Self::MARK),
                    },
                    None => Refusal::Prefix {
                        text: text.to_owned(),
                        letters: letters.to_owned(),
                    },
                },
            );
        };
        Self::of_kind(kind).ok_or_else(|| Refusal::NoCurrent {
            text: text.to_owned(),
            kind,
        })
    }
    pub fn of_kind(kind: Kind) -> Option<Self> {
        match kind {
            Kind::Space => Some(Self::Space),
            Kind::Repository => Some(Self::Repository),
            Kind::Machine => Some(Self::Machine),
            Kind::Pr => Some(Self::Pr),
            Kind::Alert | Kind::Issue | Kind::Ci | Kind::Thread | Kind::Approval => None,
            Kind::Post | Kind::Review => None,
        }
    }
    pub fn kind(self) -> Option<Kind> {
        match self {
            Self::Innermost => None,
            Self::Parent | Self::Space => Some(Kind::Space),
            Self::Repository => Some(Kind::Repository),
            Self::Machine => Some(Kind::Machine),
            Self::Pr => Some(Kind::Pr),
        }
    }
    pub fn kinds(self) -> &'static [Kind] {
        match self {
            Self::Innermost => &Self::INNERMOST,
            Self::Parent | Self::Space => &[Kind::Space],
            Self::Repository => &[Kind::Repository],
            Self::Machine => &[Kind::Machine],
            Self::Pr => &[Kind::Pr],
        }
    }
    pub const INNERMOST: [Kind; 3] = [Kind::Space, Kind::Repository, Kind::Machine];
}

impl fmt::Display for Current {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self {
            Self::Innermost => return f.write_str(Self::MARK),
            Self::Parent => return f.write_str(Self::PARENT),
            Self::Space => Kind::Space,
            Self::Repository => Kind::Repository,
            Self::Machine => Kind::Machine,
            Self::Pr => Kind::Pr,
        };
        write!(f, "{}{}", kind.prefix(), Self::MARK)
    }
}

impl FromStr for Current {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Self, Refusal> {
        Self::parse(text).unwrap_or_else(|| Err(Refusal::Malformed(text.to_owned())))
    }
}
impl Serialize for Current {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Current {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for Current {
    fn schema_name() -> Cow<'static, str> {
        "Current".into()
    }

    fn schema_id() -> Cow<'static, str> {
        concat!(module_path!(), "::Current").into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string" })
    }
}

#[cfg(test)]
mod tests;
