use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use shoal_ids::member_ids::MemberNumber;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::SpaceNumber;

use crate::{Kind, Refusal};

/// One entity, as a selector names it: a prefix and a number, after the
/// owner that numbers it where one does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Selector {
    Space(SpaceNumber),
    Machine(MemberNumber),
    Repository(RepositoryNumber),
    Alert(u64),
    Issue(RepositoryItem),
    Pr(RepositoryItem),
    Ci(RepositoryItem),
    Thread(SpaceItem),
    Approval(SpaceItem),
}

/// The number the forge gives an issue, PR or CI run in its repository,
/// with the repository when the selector names it: `r12/pr42`. Without one,
/// the context gives the repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepositoryItem {
    pub repository: Option<RepositoryNumber>,
    pub number: u64,
}

/// The number a space gives a thread or an approval request, with the
/// space when the selector names it: `s3/t2`. Without one, it is the
/// caller's own space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SpaceItem {
    pub space: Option<SpaceNumber>,
    pub number: u32,
}

impl Selector {
    /// The selector a whole selector's text spells, its prefix included.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let (owner, item) = match text.split_once('/') {
            None => (None, text),
            Some((_, rest)) if rest.contains('/') => return Err(Refusal::Chain(text.to_owned())),
            Some((owner, item)) => (Some(owner), item),
        };
        let item = Part::read(text, item)?;
        let Some(kind) = item.kind else {
            return Err(Refusal::NoKind {
                text: text.to_owned(),
                number: item.number,
                kinds: Vec::new(),
            });
        };
        let owner = match owner {
            None => None,
            Some(owner) => Some(Self::owner(text, Part::read(text, owner)?, kind)?),
        };
        Self::of(kind, owner, item.number).ok_or_else(|| Refusal::TooLarge(text.to_owned()))
    }

    /// The selector of `kind` numbered `number`, below `owner`'s number
    /// where the kind has an owner; none for a number the kind cannot hold.
    pub(crate) fn of(kind: Kind, owner: Option<u64>, number: u64) -> Option<Self> {
        let narrow = |number: u64| u32::try_from(number).ok();
        let owner = match owner {
            Some(owner) => Some(narrow(owner)?),
            None => None,
        };
        let in_repository = |number| RepositoryItem {
            repository: owner.map(RepositoryNumber::new),
            number,
        };
        let in_space = |number: u64| -> Option<SpaceItem> {
            Some(SpaceItem {
                space: owner.map(SpaceNumber::new),
                number: narrow(number)?,
            })
        };
        Some(match kind {
            Kind::Space => Self::Space(SpaceNumber::new(narrow(number)?)),
            Kind::Machine => Self::Machine(MemberNumber::new(narrow(number)?)),
            Kind::Repository => Self::Repository(RepositoryNumber::new(narrow(number)?)),
            Kind::Alert => Self::Alert(number),
            Kind::Issue => Self::Issue(in_repository(number)),
            Kind::Pr => Self::Pr(in_repository(number)),
            Kind::Ci => Self::Ci(in_repository(number)),
            Kind::Thread => Self::Thread(in_space(number)?),
            Kind::Approval => Self::Approval(in_space(number)?),
        })
    }

    /// The number of the owner `part` names for an entity of `kind`, which
    /// must be the kind that numbers it.
    fn owner(text: &str, part: Part, kind: Kind) -> Result<u64, Refusal> {
        match (part.kind, kind.owner()) {
            (Some(owner), Some(expected)) if owner == expected => Ok(part.number),
            (_, expected) => Err(Refusal::Owner {
                text: text.to_owned(),
                kind,
                owner: expected,
            }),
        }
    }

    pub fn kind(&self) -> Kind {
        match self {
            Self::Space(_) => Kind::Space,
            Self::Machine(_) => Kind::Machine,
            Self::Repository(_) => Kind::Repository,
            Self::Alert(_) => Kind::Alert,
            Self::Issue(_) => Kind::Issue,
            Self::Pr(_) => Kind::Pr,
            Self::Ci(_) => Kind::Ci,
            Self::Thread(_) => Kind::Thread,
            Self::Approval(_) => Kind::Approval,
        }
    }

    /// Its own number, without its owner's.
    pub fn number(&self) -> u64 {
        match self {
            Self::Space(number) => number.get().into(),
            Self::Machine(number) => number.get().into(),
            Self::Repository(number) => number.get().into(),
            Self::Alert(number) => *number,
            Self::Issue(item) | Self::Pr(item) | Self::Ci(item) => item.number,
            Self::Thread(item) | Self::Approval(item) => item.number.into(),
        }
    }

    /// The number of the owner it names, if it names one.
    pub fn owner_number(&self) -> Option<u64> {
        match self {
            Self::Issue(item) | Self::Pr(item) | Self::Ci(item) => {
                item.repository.map(|number| number.get().into())
            }
            Self::Thread(item) | Self::Approval(item) => {
                item.space.map(|number| number.get().into())
            }
            Self::Space(_) | Self::Machine(_) | Self::Repository(_) | Self::Alert(_) => None,
        }
    }

    /// The same entity below `owner`, the number of the kind that numbers
    /// it; itself where `owner` is none or does not fit its kind.
    pub(crate) fn with_owner(self, owner: Option<u64>) -> Self {
        match (owner, self.kind().owner()) {
            (Some(_), Some(_)) => Self::of(self.kind(), owner, self.number()).unwrap_or(self),
            _ => self,
        }
    }

    /// The same entity without the owner it names, which the reader's
    /// context gives.
    pub(crate) fn without_owner(self) -> Self {
        match self {
            Self::Issue(item) => Self::Issue(RepositoryItem {
                repository: None,
                ..item
            }),
            Self::Pr(item) => Self::Pr(RepositoryItem {
                repository: None,
                ..item
            }),
            Self::Ci(item) => Self::Ci(RepositoryItem {
                repository: None,
                ..item
            }),
            Self::Thread(item) => Self::Thread(SpaceItem {
                space: None,
                ..item
            }),
            Self::Approval(item) => Self::Approval(SpaceItem {
                space: None,
                ..item
            }),
            unowned => unowned,
        }
    }
}

/// One `/`-separated part of a selector: its kind, which its prefix gives,
/// and its number.
struct Part {
    kind: Option<Kind>,
    number: u64,
}

impl Part {
    /// The part `part` of the selector `text` spells: an optional prefix,
    /// then digits.
    fn read(text: &str, part: &str) -> Result<Self, Refusal> {
        let digits_at = part.find(|c: char| c.is_ascii_digit());
        let (letters, digits) = part.split_at(digits_at.unwrap_or(part.len()));
        let letters_only = letters.bytes().all(|byte| byte.is_ascii_alphabetic());
        if !letters_only || digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Refusal::Malformed(text.to_owned()));
        }
        let number = digits
            .parse()
            .map_err(|_| Refusal::TooLarge(text.to_owned()))?;
        let kind = match letters {
            "" => None,
            letters => Some(Self::kind(text, letters, digits)?),
        };
        Ok(Self { kind, number })
    }

    fn kind(text: &str, letters: &str, digits: &str) -> Result<Kind, Refusal> {
        if let Some(kind) = Kind::of_prefix(letters) {
            return Ok(kind);
        }
        let lower = letters.to_ascii_lowercase();
        match Kind::of_prefix(&lower).or_else(|| Kind::spelt_out(&lower)) {
            Some(kind) => Err(Refusal::Spelling {
                text: text.to_owned(),
                right: text.replacen(
                    &format!("{letters}{digits}"),
                    &format!("{}{digits}", kind.prefix()),
                    1,
                ),
            }),
            None => Err(Refusal::Prefix {
                text: text.to_owned(),
                letters: letters.to_owned(),
            }),
        }
    }
}

impl fmt::Display for Selector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        if let (Some(owner), Some(owner_kind)) = (self.owner_number(), kind.owner()) {
            write!(f, "{}{owner}/", owner_kind.prefix())?;
        }
        write!(f, "{}{}", kind.prefix(), self.number())
    }
}

impl FromStr for Selector {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Self, Refusal> {
        Self::parse(text)
    }
}

impl From<SpaceNumber> for Selector {
    fn from(number: SpaceNumber) -> Self {
        Self::Space(number)
    }
}

impl From<MemberNumber> for Selector {
    fn from(number: MemberNumber) -> Self {
        Self::Machine(number)
    }
}

impl From<RepositoryNumber> for Selector {
    fn from(number: RepositoryNumber) -> Self {
        Self::Repository(number)
    }
}

impl From<&SpaceNumber> for Selector {
    fn from(number: &SpaceNumber) -> Self {
        Self::Space(*number)
    }
}

impl From<&MemberNumber> for Selector {
    fn from(number: &MemberNumber) -> Self {
        Self::Machine(*number)
    }
}

impl From<&RepositoryNumber> for Selector {
    fn from(number: &RepositoryNumber) -> Self {
        Self::Repository(*number)
    }
}

/// A selector travels as its text, which the receiver parses again.
impl Serialize for Selector {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Selector {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for Selector {
    fn schema_name() -> Cow<'static, str> {
        "Selector".into()
    }

    fn schema_id() -> Cow<'static, str> {
        concat!(module_path!(), "::Selector").into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string" })
    }
}

#[cfg(test)]
pub(crate) mod tests;
