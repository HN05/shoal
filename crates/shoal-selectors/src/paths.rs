use std::borrow::Cow;
use std::fmt;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Current, Kind, LeaseField, LeaseKind, Property, Query, Refusal, Section};

/// What a path selects: entities, or a member of each, such as
/// `s:blocked/name`, `m1/memory/free` or `s12/progress`. A lease's path may
/// leave out the space, as `ports/web` does.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Path {
    pub entities: Entities,
    pub member: Option<Member>,
}

/// The entities a path starts from: one by its selector, a set, or the
/// current one, whose kind is known once it resolves.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Entities {
    Query(Query),
    Current(Current),
    /// The space the command acts on, which a lease's path leaves out.
    Acting,
}

/// What an entity holds that a path names after it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Member {
    Property(Property),
    Section(Section),
    /// One entry of a section, by its name, as in `s12/files/notes.md`,
    /// which may hold a `/`, as a branch's does.
    Entry {
        section: Section,
        name: String,
    },
    /// One lease by its name, as in `s12/ports/web`, or each lease of a
    /// pool, as in `s12/resources/devices`.
    Lease {
        kind: LeaseKind,
        name: String,
    },
    /// A value of one lease, as in `s12/ports/web/number`.
    LeaseValue {
        kind: LeaseKind,
        name: String,
        field: LeaseField,
    },
}

impl Path {
    /// Each path `text` spells: a `,` between `/` names siblings, so
    /// `m/memory/free,total` is `m/memory/free` and `m/memory/total`, and
    /// a group such as `memory` names each property below it.
    pub fn parse_all(text: &str) -> Result<Vec<Self>, Refusal> {
        let mut paths = Vec::new();
        for route in routes(text)? {
            paths.extend(Self::route(text, &route)?);
        }
        Ok(paths)
    }

    fn route(text: &str, segments: &[&str]) -> Result<Vec<Self>, Refusal> {
        let at =
            (segments.iter().position(|segment| names_member(segment))).unwrap_or(segments.len());
        let head = segments[..at].join("/");
        // Only a word alone is a current entity: `s3/..` steps up from one.
        let current = (at == 1).then(|| Current::parse(&head)).flatten();
        let entities = match (segments.first(), current) {
            (Some(first), _) if at == 0 && leaves_out_space(first) => Entities::Acting,
            _ if at == 0 => return Err(Refusal::Memberless(text.to_owned())),
            (_, Some(current)) => Entities::Current(current?),
            (_, None) => Entities::Query(Query::parse(&head)?),
        };
        let words = &segments[at..];
        if words.is_empty() {
            return Ok(vec![Self {
                entities,
                member: None,
            }]);
        }
        let members = Member::parse(text, entities.kind(), words)?;
        let path = |member| Self {
            entities: entities.clone(),
            member: Some(member),
        };
        Ok(members.into_iter().map(path).collect())
    }

    pub fn kind(&self) -> Option<Kind> {
        self.entities.kind()
    }

    /// Refuses a member that entities of `kind` do not hold, for a current
    /// entity, whose kind is checked once it resolves.
    pub fn check(&self, kind: Kind) -> Result<(), Refusal> {
        match &self.member {
            Some(member) if !member.held_by(kind) => Err(Refusal::Member {
                text: self.to_string(),
                kind: Some(kind),
                word: member.word(),
            }),
            _ => Ok(()),
        }
    }
}

impl Entities {
    pub fn kind(&self) -> Option<Kind> {
        match self {
            Self::Query(query) => Some(query.kind()),
            Self::Current(current) => current.kind(),
            Self::Acting => Some(Kind::Space),
        }
    }
}

impl Member {
    /// The members `words` name on entities of `kind`, where it is known.
    fn parse(text: &str, kind: Option<Kind>, words: &[&str]) -> Result<Vec<Self>, Refusal> {
        let refused = |word: &str| match Kind::spelt_out(&word.to_ascii_lowercase()) {
            Some(spelt) => Refusal::Spelling {
                text: text.to_owned(),
                right: text.replacen(word, spelt.prefix(), 1),
            },
            None => Refusal::Member {
                text: text.to_owned(),
                kind,
                word: word.to_owned(),
            },
        };
        let Some((first, entry)) = words.split_first() else {
            return Ok(Vec::new());
        };
        if let Some(section) = Section::of_word(first) {
            if let (Some(lease), [_, ..]) = (LeaseKind::of(section), entry) {
                let member = Self::lease(text, lease, entry)?;
                return match kind.is_none_or(|kind| member.held_by(kind)) {
                    true => Ok(vec![member]),
                    false => Err(match (kind, member) {
                        (Some(Kind::Machine), Self::LeaseValue { kind, name, .. }) => {
                            Refusal::MachineLeaseValue {
                                text: text.to_owned(),
                                lease: format!("{kind}/{name}"),
                            }
                        }
                        _ => refused(first),
                    }),
                };
            }
            let member = match (entry, section.entries()) {
                ([], _) => Self::Section(section),
                (entry, Some(_)) => Self::Entry {
                    section,
                    name: entry.join("/"),
                },
                ([word, ..], None) => {
                    return Err(Refusal::Entry {
                        text: text.to_owned(),
                        section,
                        word: (*word).to_owned(),
                    });
                }
            };
            return match kind.is_none_or(|kind| member.held_by(kind)) {
                true => Ok(vec![member]),
                false => Err(refused(first)),
            };
        }
        let held =
            |property: &Property| kind.is_none_or(|kind| Property::of(kind).contains(property));
        let properties: Vec<Self> = (Property::under(words).into_iter())
            .filter(held)
            .map(Self::Property)
            .collect();
        if !properties.is_empty() {
            return Ok(properties);
        }
        // The longest start of the words that names something is the last
        // valid step, and the word after it the invalid one.
        let started = (1..words.len()).rev().find_map(|end| {
            let named: Vec<Property> = (Property::under(&words[..end]).into_iter())
                .filter(held)
                .collect();
            (!named.is_empty()).then_some((end, named))
        });
        Err(match started {
            None => refused(first),
            Some((end, named)) => Refusal::Beyond {
                text: text.to_owned(),
                after: words[..end].join("/"),
                word: words[end].to_owned(),
                held: match named.as_slice() {
                    [only] if only.words() == &words[..end] => Vec::new(),
                    _ => named,
                },
            },
        })
    }

    /// The lease of `kind` that `words` name, or the value of it that a word
    /// after its name names.
    fn lease(text: &str, kind: LeaseKind, words: &[&str]) -> Result<Self, Refusal> {
        let named = kind.naming().words();
        let (name, rest) = words.split_at(named.min(words.len()));
        let refused = |word: &str| Refusal::Lease {
            text: text.to_owned(),
            kind,
            word: word.to_owned(),
        };
        if let Some(word) = name.iter().find(|word| !names_lease(word)) {
            return Err(refused(word));
        }
        let name = name.join("/");
        match rest {
            [] => Ok(Self::Lease { kind, name }),
            [word] => {
                let field = (kind.fields().iter()).find(|field| field.word() == *word);
                let field = *field.ok_or_else(|| refused(word))?;
                Ok(Self::LeaseValue { kind, name, field })
            }
            [_, word, ..] => Err(refused(word)),
        }
    }

    pub fn held_by(&self, kind: Kind) -> bool {
        match self {
            Self::Property(property) => Property::of(kind).contains(property),
            Self::Section(section) | Self::Entry { section, .. } => section.held_by(kind),
            Self::Lease { kind: lease, .. } => lease.section().held_by(kind),
            Self::LeaseValue { kind: lease, .. } => {
                kind == Kind::Space && lease.section().held_by(kind)
            }
        }
    }

    /// The word after the entity that names it, or its section.
    fn word(&self) -> String {
        match self {
            Self::Property(property) => property.path(),
            Self::Section(section) | Self::Entry { section, .. } => section.word().to_owned(),
            Self::Lease { kind, .. } | Self::LeaseValue { kind, .. } => kind.to_string(),
        }
    }
}

/// Whether `segment` starts the members of a path: a word that names no
/// kind, such as `name` or `progress`.
pub(crate) fn names_member(segment: &str) -> bool {
    !segment.is_empty()
        && segment.bytes().all(|byte| byte.is_ascii_lowercase())
        && Kind::of_prefix(segment).is_none()
}

/// Whether `segment` names leases or what a space may lease, whose paths may
/// leave out the space.
fn leaves_out_space(segment: &str) -> bool {
    Section::of_word(segment).is_some_and(|section| {
        matches!(
            section,
            Section::Leases | Section::Catalog | Section::History
        ) || LeaseKind::of(section).is_some()
    })
}

/// Whether `word` may be a lease's or a pool's name, which has only
/// letters, digits, `-` and `_`, so a path never needs to quote it.
fn names_lease(word: &str) -> bool {
    let held = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
    !word.is_empty() && word.bytes().all(held)
}

/// The segments of each path `text` spells, one per combination of the
/// siblings a `,` separates in a segment without filters or a condition.
fn routes(text: &str) -> Result<Vec<Vec<&str>>, Refusal> {
    let mut routes: Vec<Vec<&str>> = vec![Vec::new()];
    let mut entry = false;
    for segment in segments(text)? {
        let siblings: Vec<&str> = match entry || segment.contains([':', '[']) {
            true => vec![segment],
            false => segment.split(',').collect(),
        };
        entry = opens_entry(segment);
        if siblings.len() > 1 && siblings.iter().any(|sibling| sibling.is_empty()) {
            return Err(Refusal::Malformed(text.to_owned()));
        }
        routes = (routes.iter())
            .flat_map(|route| {
                siblings.iter().map(move |sibling| {
                    let mut route = route.clone();
                    route.push(*sibling);
                    route
                })
            })
            .collect();
    }
    Ok(routes)
}

/// Whether `segment` names a section whose entries the rest of a path
/// names whole, as `files` does in `s12/files/a,b.txt`.
pub(crate) fn opens_entry(segment: &str) -> bool {
    names_member(segment)
        && Section::of_word(segment).is_some_and(|section| section.entries().is_some())
}

/// The segments between the `/`s of `text` outside its conditions, which
/// name properties by their own paths, as in `m[memory/free<2GiB]`. The
/// name of a section's entry is one segment, whatever it holds.
pub(crate) fn segments(text: &str) -> Result<Vec<&str>, Refusal> {
    let mut segments = Vec::new();
    let (mut start, mut depth, mut quoted) = (0, 0usize, false);
    let mut chars = text.char_indices();
    while let Some((at, char)) = chars.next() {
        match char {
            '\\' if quoted => {
                chars.next();
            }
            '"' if depth > 0 => quoted = !quoted,
            _ if quoted => {}
            '[' => depth += 1,
            ']' => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| unclosed(text, "a `]` closes no `[`"))?;
            }
            '/' if depth == 0 => {
                let segment = &text[start..at];
                segments.push(segment);
                start = at + 1;
                if opens_entry(segment) {
                    break;
                }
            }
            _ => {}
        }
    }
    match (quoted, depth) {
        (true, _) => Err(unclosed(text, "a `\"` opens text that no `\"` closes")),
        (_, 0) => {
            segments.push(&text[start..]);
            Ok(segments)
        }
        _ => Err(unclosed(text, "a `[` opens a condition that no `]` closes")),
    }
}

fn unclosed(text: &str, problem: &str) -> Refusal {
    Refusal::Predicate {
        text: text.to_owned(),
        problem: problem.to_owned(),
    }
}

impl fmt::Display for Member {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Property(property) => property.fmt(f),
            Self::Section(section) => section.fmt(f),
            Self::Entry { section, name } => write!(f, "{section}/{name}"),
            Self::Lease { kind, name } => write!(f, "{kind}/{name}"),
            Self::LeaseValue { kind, name, field } => write!(f, "{kind}/{name}/{field}"),
        }
    }
}

impl fmt::Display for Entities {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Query(query) => query.fmt(f),
            Self::Current(current) => current.fmt(f),
            Self::Acting => Ok(()),
        }
    }
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.entities, &self.member) {
            (Entities::Acting, Some(member)) => member.fmt(f),
            (entities, Some(member)) => write!(f, "{entities}/{member}"),
            (entities, None) => entities.fmt(f),
        }
    }
}

impl Serialize for Path {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Path {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let paths = Self::parse_all(&text).map_err(serde::de::Error::custom)?;
        match <[Self; 1]>::try_from(paths) {
            Ok([path]) => Ok(path),
            Err(_) => Err(serde::de::Error::custom(format!(
                "`{text}` names several paths"
            ))),
        }
    }
}

impl JsonSchema for Path {
    fn schema_name() -> Cow<'static, str> {
        "Path".into()
    }

    fn schema_id() -> Cow<'static, str> {
        concat!(module_path!(), "::Path").into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string" })
    }
}

#[cfg(test)]
mod tests;
