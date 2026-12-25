use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use shoal_ids::member_ids::MemberNumber;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::SpaceNumber;

use crate::{Kind, Refusal};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Selector {
    Space(SpaceNumber),
    Machine(MemberNumber),
    /// This machine where it joined no network, which numbers no machine:
    /// `m.`.
    ThisMachine,
    Repository(RepositoryNumber),
    Alert(u64),
    Issue(RepositoryItem),
    Pr(RepositoryItem),
    Ci(RepositoryItem),
    Thread(SpaceItem),
    Approval(SpaceItem),
    Post(PostItem),
    Review(ReviewItem),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepositoryItem {
    pub repository: Option<RepositoryNumber>,
    pub number: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SpaceItem {
    pub space: Option<SpaceNumber>,
    pub number: u32,
}

/// A post, numbered from 1 in its conversation, whose first post is an
/// issue's or PR's body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PostItem {
    pub conversation: Conversation,
    pub number: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Conversation {
    Thread(SpaceItem),
    Issue(RepositoryItem),
    Pr(RepositoryItem),
}

/// A review, numbered from 1 among the reviews of its PR or space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReviewItem {
    pub reviewed: Reviewed,
    pub number: u32,
}

/// What a review reviews: a PR, or a space's work, which is the reader's
/// own space without a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reviewed {
    Space(Option<SpaceNumber>),
    Pr(RepositoryItem),
}

impl Conversation {
    pub fn selector(self) -> Selector {
        match self {
            Self::Thread(item) => Selector::Thread(item),
            Self::Issue(item) => Selector::Issue(item),
            Self::Pr(item) => Selector::Pr(item),
        }
    }

    pub fn of(selector: Selector) -> Option<Self> {
        match selector {
            Selector::Thread(item) => Some(Self::Thread(item)),
            Selector::Issue(item) => Some(Self::Issue(item)),
            Selector::Pr(item) => Some(Self::Pr(item)),
            _ => None,
        }
    }
}

impl Reviewed {
    /// The reviewed entity's selector; none for the reader's own space.
    pub fn selector(self) -> Option<Selector> {
        match self {
            Self::Space(space) => space.map(Selector::Space),
            Self::Pr(item) => Some(Selector::Pr(item)),
        }
    }

    pub fn of(selector: Selector) -> Option<Self> {
        match selector {
            Selector::Space(number) => Some(Self::Space(Some(number))),
            Selector::Pr(item) => Some(Self::Pr(item)),
            _ => None,
        }
    }
}

impl Selector {
    const THIS_MACHINE: &str = "m.";

    pub fn parse(text: &str) -> Result<Self, Refusal> {
        if text == Self::THIS_MACHINE {
            return Ok(Self::ThisMachine);
        }
        let (owner, item) = match text.rsplit_once('/') {
            None => (None, text),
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
        if !kind.within().is_empty() {
            return Self::within(text, owner, kind, item.number);
        }
        if owner.is_some_and(|owner| owner.contains('/')) {
            return Err(Refusal::Chain(text.to_owned()));
        }
        let owner = match owner {
            None => None,
            Some(owner) => Some(Self::owner(text, Part::read(text, owner)?, kind)?),
        };
        Self::of(kind, owner, item.number).ok_or_else(|| Refusal::TooLarge(text.to_owned()))
    }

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
            Kind::Review => Self::Review(ReviewItem {
                reviewed: Reviewed::Space(owner.map(SpaceNumber::new)),
                number: narrow(number)?,
            }),
            Kind::Post => return None,
        })
    }

    /// The post or review `number` of the entity `owner` names, which
    /// a review may leave out for the reader's own space.
    fn within(text: &str, owner: Option<&str>, kind: Kind, number: u64) -> Result<Self, Refusal> {
        let number = u32::try_from(number).map_err(|_| Refusal::TooLarge(text.to_owned()))?;
        let refused = || Refusal::Within {
            text: text.to_owned(),
            kind,
        };
        let owner = owner.map(Self::parse).transpose()?;
        Ok(match (kind, owner) {
            (Kind::Review, None) => Self::Review(ReviewItem {
                reviewed: Reviewed::Space(None),
                number,
            }),
            (Kind::Review, Some(owner)) => Self::Review(ReviewItem {
                reviewed: Reviewed::of(owner).ok_or_else(refused)?,
                number,
            }),
            (_, owner) => Self::Post(PostItem {
                conversation: owner.and_then(Conversation::of).ok_or_else(refused)?,
                number,
            }),
        })
    }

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
            Self::Machine(_) | Self::ThisMachine => Kind::Machine,
            Self::Repository(_) => Kind::Repository,
            Self::Alert(_) => Kind::Alert,
            Self::Issue(_) => Kind::Issue,
            Self::Pr(_) => Kind::Pr,
            Self::Ci(_) => Kind::Ci,
            Self::Thread(_) => Kind::Thread,
            Self::Approval(_) => Kind::Approval,
            Self::Post(_) => Kind::Post,
            Self::Review(_) => Kind::Review,
        }
    }

    pub fn number(&self) -> u64 {
        match self {
            Self::Space(number) => number.get().into(),
            Self::Machine(number) => number.get().into(),
            Self::ThisMachine => 0,
            Self::Repository(number) => number.get().into(),
            Self::Alert(number) => *number,
            Self::Issue(item) | Self::Pr(item) | Self::Ci(item) => item.number,
            Self::Thread(item) | Self::Approval(item) => item.number.into(),
            Self::Post(item) => item.number.into(),
            Self::Review(item) => item.number.into(),
        }
    }

    pub fn owner_number(&self) -> Option<u64> {
        match self {
            Self::Issue(item) | Self::Pr(item) | Self::Ci(item) => {
                item.repository.map(|number| number.get().into())
            }
            Self::Thread(item) | Self::Approval(item) => {
                item.space.map(|number| number.get().into())
            }
            Self::Post(item) => Some(item.conversation.selector().number()),
            Self::Review(item) => item.reviewed.selector().map(|reviewed| reviewed.number()),
            Self::Space(_)
            | Self::Machine(_)
            | Self::ThisMachine
            | Self::Repository(_)
            | Self::Alert(_) => None,
        }
    }

    pub(crate) fn with_owner(self, owner: Option<u64>) -> Self {
        match (owner, self.kind().owner()) {
            (Some(_), Some(_)) => Self::of(self.kind(), owner, self.number()).unwrap_or(self),
            _ => self,
        }
    }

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

struct Part {
    kind: Option<Kind>,
    number: u64,
}

impl Part {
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
        if let Self::ThisMachine = self {
            return f.write_str(Self::THIS_MACHINE);
        }
        let kind = self.kind();
        let within = match self {
            Self::Post(item) => Some(item.conversation.selector()),
            Self::Review(item) => item.reviewed.selector(),
            _ => None,
        };
        if let Some(within) = within {
            write!(f, "{within}/")?;
        }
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
