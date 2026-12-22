use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Current, Kind, Refusal, Selector};

/// Content an entity holds that `view` only shows. One name means the
/// same on every kind that has it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Progress,
    Blockers,
    Log,
    Diff,
    Conflicts,
    Edits,
    Checkpoints,
    Files,
    Leases,
    Sessions,
    Usage,
    Permissions,
    Cleanup,
    Config,
    Queue,
    Branches,
    Commits,
    Jobs,
    Code,
}

impl Section {
    pub const ALL: [Self; 19] = [
        Self::Progress,
        Self::Blockers,
        Self::Log,
        Self::Diff,
        Self::Conflicts,
        Self::Edits,
        Self::Checkpoints,
        Self::Files,
        Self::Leases,
        Self::Sessions,
        Self::Usage,
        Self::Permissions,
        Self::Cleanup,
        Self::Config,
        Self::Queue,
        Self::Branches,
        Self::Commits,
        Self::Jobs,
        Self::Code,
    ];

    pub const fn word(self) -> &'static str {
        match self {
            Self::Progress => "progress",
            Self::Blockers => "blockers",
            Self::Log => "log",
            Self::Diff => "diff",
            Self::Conflicts => "conflicts",
            Self::Edits => "edits",
            Self::Checkpoints => "checkpoints",
            Self::Files => "files",
            Self::Leases => "leases",
            Self::Sessions => "sessions",
            Self::Usage => "usage",
            Self::Permissions => "permissions",
            Self::Cleanup => "cleanup",
            Self::Config => "config",
            Self::Queue => "queue",
            Self::Branches => "branches",
            Self::Commits => "commits",
            Self::Jobs => "jobs",
            Self::Code => "code",
        }
    }

    /// What names each of its entries, as `files/notes.md` or
    /// `checkpoints/3` do; none for a section without named entries.
    pub const fn entries(self) -> Option<&'static str> {
        match self {
            Self::Files | Self::Branches | Self::Jobs => Some("name"),
            Self::Checkpoints | Self::Edits => Some("number"),
            _ => None,
        }
    }

    pub fn of_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.word() == word)
    }

    /// The sections an entity of `kind` holds, in the order its overview
    /// lists them.
    pub const fn of(kind: Kind) -> &'static [Self] {
        match kind {
            Kind::Space => &[
                Self::Progress,
                Self::Blockers,
                Self::Conflicts,
                Self::Edits,
                Self::Diff,
                Self::Checkpoints,
                Self::Files,
                Self::Leases,
                Self::Sessions,
                Self::Usage,
                Self::Permissions,
                Self::Cleanup,
                Self::Config,
                Self::Log,
            ],
            Kind::Machine => &[
                Self::Usage,
                Self::Queue,
                Self::Leases,
                Self::Config,
                Self::Log,
            ],
            Kind::Repository => &[Self::Config, Self::Branches],
            Kind::Pr => &[Self::Diff, Self::Commits],
            Kind::Ci => &[Self::Jobs, Self::Log, Self::Usage],
            Kind::Thread => &[Self::Diff, Self::Code],
            Kind::Alert => &[Self::Files],
            Kind::Issue | Kind::Approval | Kind::Post | Kind::Review => &[],
        }
    }
}

impl fmt::Display for Section {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

/// The entity a view names: by its selector, or as a current entity that
/// resolves where the command runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Viewed {
    One(Selector),
    Current(Current),
}

/// What `view` shows: an entity's overview, or one of its sections, as in
/// `s12/progress`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shown {
    pub entity: Viewed,
    pub section: Option<Section>,
}

impl Shown {
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let (head, section) = match text.rsplit_once('/') {
            Some((head, word)) if word.bytes().all(|byte| byte.is_ascii_lowercase()) => {
                match Section::of_word(word) {
                    Some(section) => (head, Some(section)),
                    None if Kind::of_prefix(word).is_some() => (text, None),
                    None => {
                        return Err(Refusal::Section {
                            text: text.to_owned(),
                            kind: None,
                            word: word.to_owned(),
                        });
                    }
                }
            }
            _ => (text, None),
        };
        let entity = match Current::parse(head) {
            Some(current) => Viewed::Current(current?),
            None => Viewed::One(Selector::parse(head)?),
        };
        let shown = Self { entity, section };
        shown.check(text)?;
        Ok(shown)
    }

    /// Refuses a section the selector's kind does not hold; a current
    /// entity's kind is checked once it resolves.
    pub fn check(&self, text: &str) -> Result<(), Refusal> {
        let (Viewed::One(selector), Some(section)) = (self.entity, self.section) else {
            return Ok(());
        };
        match Section::of(selector.kind()).contains(&section) {
            true => Ok(()),
            false => Err(Refusal::Section {
                text: text.to_owned(),
                kind: Some(selector.kind()),
                word: section.word().to_owned(),
            }),
        }
    }
}

impl fmt::Display for Viewed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::One(selector) => selector.fmt(f),
            Self::Current(current) => current.fmt(f),
        }
    }
}

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.entity.fmt(f)?;
        match self.section {
            Some(section) => write!(f, "/{section}"),
            None => Ok(()),
        }
    }
}

impl FromStr for Shown {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Self, Refusal> {
        Self::parse(text)
    }
}

#[cfg(test)]
mod tests;
