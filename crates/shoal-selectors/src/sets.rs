use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Filter, Filters, Kind, Predicate, Reader, Refusal, Relation, Selector};

/// A chain of steps, each from the set before it: `m1/s:-done/pr` is the
/// PRs of the spaces on machine 1 that are not done. Without an entity to
/// start from, the first step is a kind alone, such as `pr`. A narrowed
/// entity is a set too: `pr42:merged` holds PR 42 once it merged.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Set {
    from: Option<Selector>,
    steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Step {
    way: Way,
    filters: Option<Filters>,
    predicate: Option<Predicate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Way {
    /// The entity the set starts from itself, only as its first step, which
    /// narrows it as in `pr42:merged`.
    Itself,
    /// `/k`: the entities of kind `k` one relation away.
    To(Kind),
    /// `//k`: those, and the children of each in `k`'s hierarchy,
    /// recursively.
    Down(Kind),
    /// `/..`: the parent of each in its kind's hierarchy.
    Up,
}

/// A step as it resolves: the kind it leads to, the relation it takes,
/// if any, and the filters and condition its result keeps. A step that
/// names no state takes its relation's default filters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Walk {
    pub way: Way,
    pub kind: Kind,
    pub relation: Option<Relation>,
    pub filters: Option<Filters>,
    pub predicate: Option<Predicate>,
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
                predicate: None,
            }],
        })
    }

    pub fn from(&self) -> Option<Selector> {
        self.from
    }

    /// The same steps from `from`, an entity of the kind it starts from.
    pub fn starting(&self, from: Selector) -> Self {
        Self {
            from: Some(from),
            steps: self.steps.clone(),
        }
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

    /// Whether `:` filters may still follow its last step.
    pub(crate) fn takes_filters(&self) -> bool {
        (self.steps.last()).is_some_and(|step| step.predicate.is_none())
    }

    /// Whether a condition may still follow its last step.
    pub(crate) fn takes_condition(&self) -> bool {
        self.takes_filters() && (self.steps.last()).is_some_and(|step| step.filters.is_none())
    }

    /// The filters its last step takes without naming any.
    pub(crate) fn default_filters(&self) -> Option<Filters> {
        let unnamed = (self.steps.last()).is_some_and(|step| step.filters.is_none());
        self.walk().pop().filter(|_| unnamed)?.filters
    }

    /// Each step in order, with the kind it leads to and its relation.
    pub fn walk(&self) -> Vec<Walk> {
        let mut from = self.from.map(|from| from.kind());
        let mut walked = Vec::with_capacity(self.steps.len());
        for step in &self.steps {
            let kind = match step.way {
                Way::To(kind) | Way::Down(kind) => kind,
                Way::Itself => from.expect("a narrowed entity starts its set"),
                Way::Up => from.expect("`..` follows a kind"),
            };
            let relation = match step.way {
                Way::To(kind) | Way::Down(kind) => {
                    from.and_then(|from| Relation::between(from, kind))
                }
                Way::Itself | Way::Up => None,
            };
            let names_states =
                (step.predicate.as_ref()).is_some_and(|predicate| !predicate.states().is_empty());
            let filters = (step.filters.clone()).or_else(|| {
                let defaulting = defaulting(from, kind, relation).filter(|_| !names_states);
                defaulting?.default_filters()
            });
            walked.push(Walk {
                way: step.way,
                kind,
                relation,
                filters,
                predicate: step.predicate.clone(),
            });
            from = Some(kind);
        }
        walked
    }
}

impl Walk {
    /// The states its filters and condition name.
    pub fn named(&self) -> Vec<Filter> {
        let filters = self.filters.iter().flat_map(Filters::named);
        let predicate = self.predicate.iter().flat_map(Predicate::states);
        filters.chain(predicate).collect()
    }

    /// Whether every member it keeps is in the state `filter`.
    pub fn requires(&self, filter: Filter) -> bool {
        let filters = (self.filters.as_ref()).is_some_and(|filters| filters.requires(filter));
        filters || (self.predicate.as_ref()).is_some_and(|predicate| predicate.requires(filter))
    }

    /// Whether it keeps only some of what its step reaches.
    pub fn narrows(&self) -> bool {
        self.filters.is_some() || self.predicate.is_some()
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
        let segments = crate::paths::segments(text)?;
        let at = (segments.iter())
            .position(|segment| starts_steps(segment))
            .unwrap_or(segments.len());
        let (entity, onward) = segments.split_at(at);
        let (from, itself) = match entity {
            [] => (None, None),
            entity => {
                let (from, itself) = chain_start(text, entity)?;
                (Some(from), itself)
            }
        };
        let onward = steps(text, from.map(|from| from.kind()), onward)?;
        let steps: Vec<Step> = itself.into_iter().chain(onward).collect();
        Ok(match (from, steps.as_slice()) {
            (Some(from), []) => Self::One(from),
            _ => Self::Set(Set { from, steps }),
        })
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
    let head = head(segment);
    head.is_empty() || head == UP || head.bytes().all(|byte| byte.is_ascii_alphabetic())
}

const UP: &str = "..";

/// The part of `segment` before its filters or condition.
pub(crate) fn head(segment: &str) -> &str {
    let end = segment.find([':', '[']).unwrap_or(segment.len());
    &segment[..end]
}

/// The entity `segments` name, with the step that narrows it where its last
/// segment does, as in `r12/pr42:merged`.
fn chain_start(text: &str, segments: &[&str]) -> Result<(Selector, Option<Step>), Refusal> {
    let (last, owners) = segments.split_last().expect("an entity takes a segment");
    if owners.iter().any(|owner| owner.contains([':', '['])) {
        return Err(Refusal::FilteredOwner(text.to_owned()));
    }
    let narrowed = Narrowed::of(text, last)?;
    let entity: Vec<&str> = (owners.iter().copied())
        .chain(std::iter::once(narrowed.head))
        .collect();
    let from = Selector::parse(&entity.join("/"))?;
    let (filters, predicate) = narrowed.read(text, last, from.kind())?;
    let itself = (filters.is_some() || predicate.is_some()).then_some(Step {
        way: Way::Itself,
        filters,
        predicate,
    });
    Ok((from, itself))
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
        let narrowed = Narrowed::of(text, segment)?;
        let (way, kind) = match narrowed.head {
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
        let (filters, predicate) = narrowed.read(text, segment, kind)?;
        steps.push(Step {
            way,
            filters,
            predicate,
        });
        from = Some(kind);
        down = false;
    }
    match down {
        true => Err(malformed()),
        false => Ok(steps),
    }
}

/// A segment split into the kind or the entity it names and the filters or the
/// condition that narrow it, as in `pr:failing` or `s[priority>80]`.
struct Narrowed<'a> {
    head: &'a str,
    filters: Option<&'a str>,
    predicate: Option<&'a str>,
}

impl<'a> Narrowed<'a> {
    fn of(text: &str, segment: &'a str) -> Result<Self, Refusal> {
        let head = head(segment);
        let rest = &segment[head.len()..];
        let Some(open) = rest.find('[') else {
            return Ok(Self {
                head,
                filters: rest.strip_prefix(':'),
                predicate: None,
            });
        };
        let (before, bracketed) = rest.split_at(open);
        let (predicate, after) = match bracketed.rfind(']') {
            Some(close) => (&bracketed[1..close], &bracketed[close + 1..]),
            None => return Err(Refusal::Malformed(text.to_owned())),
        };
        let filters = match (before, after) {
            ("", "") => None,
            (filters, "") | ("", filters) => Some(
                filters
                    .strip_prefix(':')
                    .ok_or_else(|| Refusal::Malformed(text.to_owned()))?,
            ),
            _ => return Err(Refusal::Malformed(text.to_owned())),
        };
        Ok(Self {
            head,
            filters,
            predicate: Some(predicate),
        })
    }

    /// The filters or the condition, never both, that it narrows `kind` by.
    fn read(
        &self,
        text: &str,
        segment: &str,
        kind: Kind,
    ) -> Result<(Option<Filters>, Option<Predicate>), Refusal> {
        let filters = (self.filters)
            .map(|filters| Filters::parse(text, kind, filters))
            .transpose()?;
        let predicate = (self.predicate)
            .map(|predicate| Predicate::parse(text, kind, predicate))
            .transpose()?;
        if let (Some(filters), Some(predicate)) = (&filters, &predicate) {
            return Err(mixed(text, segment, self.head, filters, predicate));
        }
        Ok((filters, predicate))
    }
}

/// The refusal of a segment that narrows its kind both with `:` filters and
/// a condition, which suggests the one condition that says both.
fn mixed(
    text: &str,
    segment: &str,
    head: &str,
    filters: &Filters,
    predicate: &Predicate,
) -> Refusal {
    let both = Predicate::All(vec![Predicate::of_filters(filters), predicate.clone()]);
    let at = text.rfind(segment).unwrap_or_default();
    let suggestion = format!(
        "{}{head}[{both}]{}",
        &text[..at],
        &text[at + segment.len()..]
    );
    Refusal::Mixed {
        text: text.to_owned(),
        suggestion,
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
            let follows = at > 0 || self.from.is_some();
            if follows && step.way != Way::Itself {
                f.write_str("/")?;
            }
            match step.way {
                Way::Itself => {}
                Way::To(kind) => f.write_str(kind.prefix())?,
                Way::Down(kind) => write!(f, "/{}", kind.prefix())?,
                Way::Up => f.write_str(UP)?,
            }
            if let Some(filters) = &step.filters {
                write!(f, "{filters}")?;
            }
            if let Some(predicate) = &step.predicate {
                write!(f, "[{predicate}]")?;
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
