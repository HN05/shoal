//! The numbers of threads and approval requests: the number of the space
//! they belong to, then the item's own number within it, written `3.2`.
use std::{borrow::Cow, fmt, str::FromStr};

use anyhow::{Context, Result, bail};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize, ser::SerializeStruct};

use shoal_ids::space_ids::SpaceNumber;

/// A thread or approval request by its space's number and its own. Both
/// kinds share one sequence per space, so a number names one item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemNumber {
    pub space: SpaceNumber,
    pub item: u32,
}

impl fmt::Display for ItemNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.space, self.item)
    }
}

impl FromStr for ItemNumber {
    type Err = anyhow::Error;

    /// `S.N`; a bare number names no space, so it is refused with the form
    /// that does.
    fn from_str(text: &str) -> Result<Self> {
        let Some((space, item)) = text.split_once('.') else {
            if text.parse::<u32>().is_ok() {
                bail!(
                    "{text} names no space: threads and approval requests are numbered SPACE.ITEM, such as 3.{text}"
                );
            }
            bail!("invalid number {text}: expected SPACE.ITEM, such as 3.2");
        };
        let part = |part: &str| {
            part.parse::<u32>()
                .ok()
                .filter(|number| *number > 0)
                .with_context(|| format!("invalid number {text}: expected SPACE.ITEM, such as 3.2"))
        };
        Ok(Self {
            space: SpaceNumber::new(part(space)?),
            item: part(item)?,
        })
    }
}

/// A thread or an approval request, which share their numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Thread,
    Approval,
}

impl ItemKind {
    /// The refusal of `number`, which names an item of this kind, given
    /// where the other kind is expected.
    pub fn misdirected(self, number: ItemNumber) -> String {
        match self {
            Self::Thread => format!("{number} is a thread; use shoal view thread {number}"),
            Self::Approval => {
                format!("{number} is an approval request; use shoal approvals {number}")
            }
        }
    }
}

/// Fields of the records an item number flattens into: both numbers and the
/// `3.2` text.
const FIELDS: [&str; 3] = ["space_number", "item", "number"];

impl Serialize for ItemNumber {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("ItemNumber", FIELDS.len())?;
        fields.serialize_field(FIELDS[0], &self.space)?;
        fields.serialize_field(FIELDS[1], &self.item)?;
        fields.serialize_field(FIELDS[2], &self.to_string())?;
        fields.end()
    }
}

impl<'de> Deserialize<'de> for ItemNumber {
    /// Reads both numbers; the text repeats them.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Numbers {
            #[serde(default)]
            space_number: SpaceNumber,
            #[serde(default)]
            item: u32,
        }
        let Numbers { space_number, item } = Numbers::deserialize(deserializer)?;
        Ok(Self {
            space: space_number,
            item,
        })
    }
}

impl JsonSchema for ItemNumber {
    fn schema_name() -> Cow<'static, str> {
        "ItemNumber".into()
    }

    fn schema_id() -> Cow<'static, str> {
        concat!(module_path!(), "::ItemNumber").into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "object",
            "properties": {
                (FIELDS[0]): generator.subschema_for::<SpaceNumber>(),
                (FIELDS[1]): generator.subschema_for::<u32>(),
                (FIELDS[2]): { "type": "string" },
            },
            "required": FIELDS,
        })
    }
}

#[cfg(test)]
mod tests;
