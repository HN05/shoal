use std::borrow::Cow;

use anyhow::{Result, bail};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize, ser::SerializeStruct};

use shoal_ids::space_ids::SpaceNumber;
use shoal_selectors::{Kind, Position, Selector, SpaceItem};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemNumber {
    pub space: SpaceNumber,
    pub item: u32,
}

impl ItemNumber {
    pub fn thread(self) -> Selector {
        ItemKind::Thread.selector(self)
    }

    pub fn approval(self) -> Selector {
        ItemKind::Approval.selector(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Thread,
    Approval,
}

impl ItemKind {
    pub const fn kind(self) -> Kind {
        match self {
            Self::Thread => Kind::Thread,
            Self::Approval => Kind::Approval,
        }
    }

    pub fn selector(self, number: ItemNumber) -> Selector {
        let item = SpaceItem {
            space: Some(number.space),
            number: number.item,
        };
        match self {
            Self::Thread => Selector::Thread(item),
            Self::Approval => Selector::Approval(item),
        }
    }

    pub fn misdirected(self, number: ItemNumber) -> String {
        let selector = self.selector(number);
        match self {
            Self::Thread => format!("{selector} is a thread; use shoal view {selector}"),
            Self::Approval => {
                format!("{selector} is an approval request; use shoal approvals {selector}")
            }
        }
    }

    /// The number `text` names of an item of this kind: its whole selector,
    /// or, since the position takes only this kind, its own number, which
    /// names it in the caller's space. The space is none for the latter.
    pub fn parse(self, text: &str) -> Result<(Option<SpaceNumber>, u32)> {
        let position = match self {
            Self::Thread => Position::of(&[Kind::Thread]),
            Self::Approval => Position::of(&[Kind::Approval]),
        };
        match position.parse(text)? {
            Selector::Thread(item) | Selector::Approval(item) if item.number > 0 => {
                Ok((item.space, item.number))
            }
            _ => bail!("{} are numbered from 1, not `{text}`", self.plural()),
        }
    }

    pub fn named(self, space: Option<SpaceNumber>, item: u32) -> Selector {
        let item = SpaceItem {
            space,
            number: item,
        };
        match self {
            Self::Thread => Selector::Thread(item),
            Self::Approval => Selector::Approval(item),
        }
    }

    pub fn resolve(
        self,
        space: Option<SpaceNumber>,
        item: u32,
        own: Option<SpaceNumber>,
    ) -> Result<ItemNumber> {
        match space.or(own) {
            Some(space) => Ok(ItemNumber { space, item }),
            None => {
                let given = self.named(None, item);
                let whole = self.named(Some(SpaceNumber::new(3)), item);
                bail!("{given} names no space outside one: name its space too, such as {whole}")
            }
        }
    }

    fn plural(self) -> &'static str {
        match self {
            Self::Thread => "threads",
            Self::Approval => "approval requests",
        }
    }
}

pub mod as_thread {
    use super::*;

    pub fn serialize<S: serde::Serializer>(
        number: &ItemNumber,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        super::serialize(number, ItemKind::Thread, serializer)
    }

    pub fn schema(generator: &mut SchemaGenerator) -> Schema {
        super::schema(generator)
    }
}

pub mod as_approval {
    use super::*;

    pub fn serialize<S: serde::Serializer>(
        number: &ItemNumber,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        super::serialize(number, ItemKind::Approval, serializer)
    }

    pub fn schema(generator: &mut SchemaGenerator) -> Schema {
        super::schema(generator)
    }
}

const FIELDS: [&str; 3] = ["space_number", "item", "selector"];

const STORED: [&str; 3] = ["space_number", "item", "number"];

fn serialize<S: serde::Serializer>(
    number: &ItemNumber,
    kind: ItemKind,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut fields = serializer.serialize_struct("ItemNumber", FIELDS.len())?;
    fields.serialize_field(FIELDS[0], &number.space)?;
    fields.serialize_field(FIELDS[1], &number.item)?;
    fields.serialize_field(FIELDS[2], &kind.selector(*number))?;
    fields.end()
}

fn schema(generator: &mut SchemaGenerator) -> Schema {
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

/// A number alone, as the store keeps it, gives both numbers and the text
/// `S.N` of them; a protocol record flattens it with its kind's selector
/// instead, through [`as_thread`] or [`as_approval`].
impl Serialize for ItemNumber {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("ItemNumber", STORED.len())?;
        fields.serialize_field(STORED[0], &self.space)?;
        fields.serialize_field(STORED[1], &self.item)?;
        fields.serialize_field(STORED[2], &format!("{}.{}", self.space.get(), self.item))?;
        fields.end()
    }
}

impl<'de> Deserialize<'de> for ItemNumber {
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
                (STORED[0]): generator.subschema_for::<SpaceNumber>(),
                (STORED[1]): generator.subschema_for::<u32>(),
                (STORED[2]): { "type": "string" },
            },
            "required": STORED,
        })
    }
}

#[cfg(test)]
mod tests;
