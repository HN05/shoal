use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Filters, Kind, Reader, Refusal, Relation, Selector};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Set {
    from: Option<Selector>,
    kind: Kind,
    filters: Option<Filters>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Query {
    One(Selector),
    Set(Set),
}

impl Set {
    /// The set one step from `from` to its entities of `kind`, under the
    /// step's default filters; none where no step leads there.
    pub fn step(from: Selector, kind: Kind) -> Option<Self> {
        Relation::between(from.kind(), kind)?;
        Some(Self {
            from: Some(from),
            kind,
            filters: None,
        })
    }

    pub fn from(&self) -> Option<Selector> {
        self.from
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn relation(&self) -> Option<Relation> {
        let from = self.from?;
        Relation::between(from.kind(), self.kind)
    }

    pub fn filters(&self) -> Option<Filters> {
        (self.filters.clone()).or_else(|| self.relation()?.default_filters())
    }
}

impl Query {
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let (head, filters) = match text.split_once(':') {
            Some((head, filters)) => (head, Some(filters)),
            None => (text, None),
        };
        let (from, last) = match head.rsplit_once('/') {
            Some((from, last)) => (Some(from), last),
            None => (None, head),
        };
        if last.is_empty() || !last.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return match filters {
                Some(_) => Err(Refusal::FilteredOne(text.to_owned())),
                None => Selector::parse(head).map(Self::One),
            };
        }
        let kind = set_kind(text, last)?;
        let from = match from {
            None => None,
            Some(from) => Some(step_from(text, from, kind)?),
        };
        let filters = (filters.map(|filters| Filters::parse(text, kind, filters))).transpose()?;
        Ok(Self::Set(Set {
            from,
            kind,
            filters,
        }))
    }

    pub fn kind(&self) -> Kind {
        match self {
            Self::One(selector) => selector.kind(),
            Self::Set(set) => set.kind,
        }
    }

    /// It as `reader` names it, its owners left out where they are the
    /// reader's.
    pub fn read_by(&self, reader: &Reader) -> Self {
        match self {
            Self::Set(set) if set.from.is_some() && set.from == reader.owner_of(set.kind) => {
                Self::Set(Set {
                    from: None,
                    ..set.clone()
                })
            }
            _ => self.with_selector(|selector| reader.read(selector)),
        }
    }

    /// It in full, with the owners that `reader`, who wrote it, left out.
    pub fn whole_for(&self, reader: &Reader) -> Self {
        match self {
            Self::Set(set) if set.from.is_none() => Self::Set(Set {
                from: reader.owner_of(set.kind),
                ..set.clone()
            }),
            _ => self.with_selector(|selector| reader.whole(selector)),
        }
    }

    fn with_selector(&self, map: impl Fn(Selector) -> Selector) -> Self {
        match self {
            Self::One(selector) => Self::One(map(*selector)),
            Self::Set(set) => Self::Set(Set {
                from: set.from.map(map),
                ..set.clone()
            }),
        }
    }
}

fn set_kind(text: &str, letters: &str) -> Result<Kind, Refusal> {
    if let Some(kind) = Kind::of_prefix(letters) {
        return Ok(kind);
    }
    let lower = letters.to_ascii_lowercase();
    match Kind::of_prefix(&lower).or_else(|| Kind::spelt_out(&lower)) {
        Some(kind) => {
            let at = text.rfind(letters).unwrap_or_default();
            let right = format!(
                "{}{}{}",
                &text[..at],
                kind.prefix(),
                &text[at + letters.len()..]
            );
            Err(Refusal::Spelling {
                text: text.to_owned(),
                right,
            })
        }
        None => Err(Refusal::Prefix {
            text: text.to_owned(),
            letters: letters.to_owned(),
        }),
    }
}

fn step_from(text: &str, from: &str, kind: Kind) -> Result<Selector, Refusal> {
    let selector = match Selector::parse(from) {
        Ok(selector) => selector,
        Err(_) if from.contains('/') => return Err(Refusal::Chain(text.to_owned())),
        Err(refusal) => return Err(refusal),
    };
    match Relation::between(selector.kind(), kind) {
        Some(_) => Ok(selector),
        None => Err(Refusal::Step {
            text: text.to_owned(),
            from: selector.kind(),
            to: kind,
        }),
    }
}

impl fmt::Display for Set {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(from) = self.from {
            write!(f, "{from}/")?;
        }
        f.write_str(self.kind.prefix())?;
        match &self.filters {
            Some(filters) => write!(f, "{filters}"),
            None => Ok(()),
        }
    }
}

impl fmt::Display for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::One(selector) => selector.fmt(f),
            Self::Set(set) => set.fmt(f),
        }
    }
}

impl FromStr for Query {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Self, Refusal> {
        Self::parse(text)
    }
}

impl From<Selector> for Query {
    fn from(selector: Selector) -> Self {
        Self::One(selector)
    }
}

impl Serialize for Query {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Query {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for Query {
    fn schema_name() -> Cow<'static, str> {
        "Query".into()
    }

    fn schema_id() -> Cow<'static, str> {
        concat!(module_path!(), "::Query").into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string" })
    }
}

#[cfg(test)]
pub(crate) mod tests;
