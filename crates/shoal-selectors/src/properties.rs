use std::borrow::Cow;
use std::fmt;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Kind;

/// A value an entity holds that a path selects or a predicate compares,
/// such as a space's `name` or a machine's `memory/free`. One name means the
/// same on every kind that has it, and each kind takes the closed set
/// [`Property::of`] lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Property {
    Name,
    Title,
    State,
    Mode,
    Worktree,
    Priority,
    Paused,
    Agents,
    MemoryFree,
    Checks,
    Decision,
    Conflicted,
    Workflow,
    Message,
    Text,
}

/// The type of a property's values, which decides the literals and the
/// comparisons a predicate takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "PropertyType")]
pub enum Type {
    Text,
    Number,
    Bytes,
    Bool,
}

impl Property {
    pub const ALL: [Self; 15] = [
        Self::Name,
        Self::Title,
        Self::State,
        Self::Mode,
        Self::Worktree,
        Self::Priority,
        Self::Paused,
        Self::Agents,
        Self::MemoryFree,
        Self::Checks,
        Self::Decision,
        Self::Conflicted,
        Self::Workflow,
        Self::Message,
        Self::Text,
    ];

    /// The words of its path after the entity, as in `memory/free`.
    pub const fn words(self) -> &'static [&'static str] {
        match self {
            Self::Name => &["name"],
            Self::Title => &["title"],
            Self::State => &["state"],
            Self::Mode => &["mode"],
            Self::Worktree => &["worktree"],
            Self::Priority => &["priority"],
            Self::Paused => &["paused"],
            Self::Agents => &["agents"],
            Self::MemoryFree => &["memory", "free"],
            Self::Checks => &["checks"],
            Self::Decision => &["decision"],
            Self::Conflicted => &["conflicted"],
            Self::Workflow => &["workflow"],
            Self::Message => &["message"],
            Self::Text => &["text"],
        }
    }

    pub const fn value_type(self) -> Type {
        match self {
            Self::Name
            | Self::Title
            | Self::State
            | Self::Mode
            | Self::Checks
            | Self::Decision
            | Self::Workflow
            | Self::Message
            | Self::Text => Type::Text,
            Self::Priority | Self::Agents => Type::Number,
            Self::MemoryFree => Type::Bytes,
            Self::Worktree | Self::Paused | Self::Conflicted => Type::Bool,
        }
    }

    /// The properties an entity of `kind` holds, in the order a view
    /// lists them.
    pub const fn of(kind: Kind) -> &'static [Self] {
        match kind {
            Kind::Space => &[
                Self::Name,
                Self::State,
                Self::Mode,
                Self::Worktree,
                Self::Priority,
            ],
            Kind::Machine => &[
                Self::Name,
                Self::State,
                Self::Agents,
                Self::MemoryFree,
                Self::Paused,
            ],
            Kind::Repository => &[Self::Name],
            Kind::Issue => &[Self::Title, Self::State],
            Kind::Pr => &[
                Self::Title,
                Self::State,
                Self::Checks,
                Self::Decision,
                Self::Conflicted,
            ],
            Kind::Ci => &[Self::Workflow, Self::State],
            Kind::Thread => &[Self::Name, Self::State],
            Kind::Alert => &[Self::Message, Self::State],
            Kind::Approval => &[Self::Name, Self::State],
            Kind::Post => &[Self::Text],
            Kind::Review => &[Self::State],
        }
    }

    /// The properties whose path is `words`, or starts with them: a group
    /// such as `memory` selects each property below it.
    pub fn under(words: &[&str]) -> Vec<Self> {
        let starts = |property: &Self| property.words().starts_with(words);
        Self::ALL.into_iter().filter(starts).collect()
    }

    pub fn path(self) -> String {
        self.words().join("/")
    }
}

impl fmt::Display for Property {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.path())
    }
}

impl Serialize for Property {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Property {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let named = Self::ALL
            .into_iter()
            .find(|property| property.path() == text);
        named.ok_or_else(|| serde::de::Error::custom(format!("`{text}` names no property")))
    }
}

impl JsonSchema for Property {
    fn schema_name() -> Cow<'static, str> {
        "Property".into()
    }

    fn schema_id() -> Cow<'static, str> {
        concat!(module_path!(), "::Property").into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let paths: Vec<String> = Self::ALL.iter().map(|property| property.path()).collect();
        json_schema!({ "type": "string", "enum": paths })
    }
}

impl Type {
    pub const fn noun(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Number => "number",
            Self::Bytes => "size",
            Self::Bool => "yes or no",
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.noun())
    }
}

#[cfg(test)]
mod tests;
