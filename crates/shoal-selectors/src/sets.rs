use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Filters, Kind, Reader, Refusal, Relation, Selector};

/// A chain of steps, each from the set before it: `m1/s:-done/pr` is the
/// PRs of the spaces on machine 1 that are not done. Without an entity to
/// start from, the first step is a kind alone, such as `pr`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Set {
    from: Option<Selector>,
    steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Step {
    way: Way,
    filters: Option<Filters>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Way {
    /// `/k`: the entities of kind `k` one relation away.
    To(Kind),
    /// `//k`: those, and the children of each in `k`'s hierarchy,
    /// recursively.
    Down(Kind),
    /// `/..`: the parent of each in its kind's hierarchy.
    Up,
}

/// A step as it resolves: the kind it leads to, the relation it takes,
/// if any, and the filters its result keeps, its relation's default
/// where it names none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Walk {
    pub way: Way,
    pub kind: Kind,
    pub relation: Option<Relation>,
    pub filters: Option<Filters>,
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
            steps: vec![Step {
                way: Way::To(kind),
                filters: None,
            }],
        })
    }

    pub fn from(&self) -> Option<Selector> {
        self.from
    }

    pub fn kind(&self) -> Kind {
        let last = self.walk().pop();
        last.expect("a set takes at least one step").kind
    }

    /// The kind of the first step, whose owner a set without a start
    /// takes from its context.
    fn first_kind(&self) -> Kind {
        let first = self.walk().into_iter().next();
        first.expect("a set takes at least one step").kind
    }

    /// Each step in order, with the kind it leads to and its relation.
    pub fn walk(&self) -> Vec<Walk> {
        let mut from = self.from.map(|from| from.kind());
        let mut walked = Vec::with_capacity(self.steps.len());
        for step in &self.steps {
            let kind = match step.way {
                Way::To(kind) | Way::Down(kind) => kind,
                Way::Up => from.expect("`..` follows a kind"),
            };
            let relation = match step.way {
                Way::To(kind) | Way::Down(kind) => {
                    from.and_then(|from| Relation::between(from, kind))
                }
                Way::Up => None,
            };
            let filters = (step.filters.clone())
                .or_else(|| defaulting(from, kind, relation)?.default_filters());
            walked.push(Walk {
                way: step.way,
                kind,
                relation,
                filters,
            });
            from = Some(kind);
        }
        walked
    }
}

/// The relation whose default filters a step takes: its own, else, for a
/// kind alone, the one from the owner the context supplies.
fn defaulting(from: Option<Kind>, kind: Kind, relation: Option<Relation>) -> Option<Relation> {
    match from {
        Some(_) => relation,
        None => Relation::between(kind.owner()?, kind),
    }
}

impl Query {
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let segments: Vec<&str> = text.split('/').collect();
        let Some(at) = segments.iter().position(|segment| starts_steps(segment)) else {
            return match text.contains(':') {
                true => Err(Refusal::FilteredOne(text.to_owned())),
                false => Selector::parse(text).map(Self::One),
            };
        };
        let from = match at {
            0 => None,
            at => Some(chain_start(text, &segments[..at].join("/"))?),
        };
        let steps = steps(text, from.map(|from| from.kind()), &segments[at..])?;
        Ok(Self::Set(Set { from, steps }))
    }

    pub fn kind(&self) -> Kind {
        match self {
            Self::One(selector) => selector.kind(),
            Self::Set(set) => set.kind(),
        }
    }

    /// It as `reader` names it, its owners left out where they are the
    /// reader's.
    pub fn read_by(&self, reader: &Reader) -> Self {
        match self {
            Self::Set(set)
                if set.from.is_some() && set.from == reader.owner_of(set.first_kind()) =>
            {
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
                from: reader.owner_of(set.first_kind()),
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

/// Whether `segment` is a step rather than part of an entity's selector:
/// a kind alone, `..`, or the empty segment of `//`.
fn starts_steps(segment: &str) -> bool {
    let head = segment.split_once(':').map_or(segment, |(head, _)| head);
    head.is_empty() || head == UP || head.bytes().all(|byte| byte.is_ascii_alphabetic())
}

const UP: &str = "..";

fn chain_start(text: &str, from: &str) -> Result<Selector, Refusal> {
    if from.contains(':') {
        return Err(Refusal::FilteredOne(text.to_owned()));
    }
    Selector::parse(from)
}

fn steps(text: &str, mut from: Option<Kind>, segments: &[&str]) -> Result<Vec<Step>, Refusal> {
    let malformed = || Refusal::Malformed(text.to_owned());
    let mut steps = Vec::new();
    let mut down = false;
    for segment in segments {
        if segment.is_empty() {
            if down || from.is_none() {
                return Err(malformed());
            }
            down = true;
            continue;
        }
        let (head, filters) = match segment.split_once(':') {
            Some((head, filters)) => (head, Some(filters)),
            None => (*segment, None),
        };
        let (way, kind) = match head {
            UP => {
                let kind = from.filter(|_| !down).ok_or_else(malformed)?;
                (Way::Up, hierarchical(text, kind)?)
            }
            "" => return Err(malformed()),
            letters if starts_steps(letters) => {
                let kind = set_kind(text, letters)?;
                let way = match down {
                    true => Way::Down(hierarchical(text, kind)?),
                    false => Way::To(kind),
                };
                if let Some(from) = from {
                    stepped(text, from, kind)?;
                }
                (way, kind)
            }
            _ => return Err(Refusal::Chain(text.to_owned())),
        };
        let filters = (filters.map(|filters| Filters::parse(text, kind, filters))).transpose()?;
        steps.push(Step { way, filters });
        from = Some(kind);
        down = false;
    }
    match down {
        true => Err(malformed()),
        false => Ok(steps),
    }
}

fn hierarchical(text: &str, kind: Kind) -> Result<Kind, Refusal> {
    match kind.children() {
        Some(_) => Ok(kind),
        None => Err(Refusal::Hierarchy {
            text: text.to_owned(),
            kind,
        }),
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

fn stepped(text: &str, from: Kind, kind: Kind) -> Result<Relation, Refusal> {
    Relation::between(from, kind).ok_or_else(|| Refusal::Step {
        text: text.to_owned(),
        from,
        to: kind,
    })
}

impl fmt::Display for Set {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(from) = self.from {
            write!(f, "{from}")?;
        }
        for (at, step) in self.steps.iter().enumerate() {
            if at > 0 || self.from.is_some() {
                f.write_str("/")?;
            }
            match step.way {
                Way::To(kind) => f.write_str(kind.prefix())?,
                Way::Down(kind) => write!(f, "/{}", kind.prefix())?,
                Way::Up => f.write_str(UP)?,
            }
            if let Some(filters) = &step.filters {
                write!(f, "{filters}")?;
            }
        }
        Ok(())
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
