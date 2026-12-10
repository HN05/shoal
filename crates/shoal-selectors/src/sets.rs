use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Filters, Kind, Refusal, Relation, Selector};

/// A set of one kind's entities, which a kind without a number names:
/// those one step from an entity, `m1/s`, or without one those the
/// context gives, `pr`. Its filters keep some of them: `r12/pr:failing`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Set {
    from: Option<Selector>,
    kind: Kind,
    filters: Option<Filters>,
}

/// What a selector names: one entity or a set.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Query {
    One(Selector),
    Set(Set),
}

impl Set {
    /// The entity it steps from; none for every entity of its kind that
    /// the context gives.
    pub fn from(&self) -> Option<Selector> {
        self.from
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The step from its entity, which parsing checked exists.
    pub fn relation(&self) -> Option<Relation> {
        let from = self.from?;
        Relation::between(from.kind(), self.kind)
    }

    /// The filters that keep its members: its own, else its relation's
    /// default.
    pub fn filters(&self) -> Option<Filters> {
        (self.filters.clone()).or_else(|| self.relation()?.default_filters())
    }
}

impl Query {
    /// What a selector's text names, its prefix included.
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

    /// The kind of what it names.
    pub fn kind(&self) -> Kind {
        match self {
            Self::One(selector) => selector.kind(),
            Self::Set(set) => set.kind,
        }
    }
}

/// The kind whose prefix `letters`, a set's last part, is.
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

/// The entity `from` names, from which a step leads to a set of `kind`. A
/// set before the step makes a chain.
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

/// A selector travels as its text, which the receiver parses again.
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
