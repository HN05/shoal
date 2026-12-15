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
    Blocker,
    Log,
    Diff,
    Conflict,
    Edit,
    Checkpoint,
    File,
    Lease,
    Session,
    Usage,
    Permission,
    Cleanup,
    Config,
    Queue,
    Label,
    Branch,
    Commit,
    Job,
    Code,
}

impl Section {
    pub const ALL: [Self; 20] = [
        Self::Progress,
        Self::Blocker,
        Self::Log,
        Self::Diff,
        Self::Conflict,
        Self::Edit,
        Self::Checkpoint,
        Self::File,
        Self::Lease,
        Self::Session,
        Self::Usage,
        Self::Permission,
        Self::Cleanup,
        Self::Config,
        Self::Queue,
        Self::Label,
        Self::Branch,
        Self::Commit,
        Self::Job,
        Self::Code,
    ];

    pub const fn word(self) -> &'static str {
        match self {
            Self::Progress => "progress",
            Self::Blocker => "blocker",
            Self::Log => "log",
            Self::Diff => "diff",
            Self::Conflict => "conflict",
            Self::Edit => "edit",
            Self::Checkpoint => "checkpoint",
            Self::File => "file",
            Self::Lease => "lease",
            Self::Session => "session",
            Self::Usage => "usage",
            Self::Permission => "permission",
            Self::Cleanup => "cleanup",
            Self::Config => "config",
            Self::Queue => "queue",
            Self::Label => "label",
            Self::Branch => "branch",
            Self::Commit => "commit",
            Self::Job => "job",
            Self::Code => "code",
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
                Self::Blocker,
                Self::Conflict,
                Self::Edit,
                Self::Diff,
                Self::Checkpoint,
                Self::File,
                Self::Lease,
                Self::Session,
                Self::Usage,
                Self::Permission,
                Self::Cleanup,
                Self::Config,
                Self::Log,
            ],
            Kind::Machine => &[
                Self::Usage,
                Self::Queue,
                Self::Lease,
                Self::Config,
                Self::Log,
            ],
            Kind::Repository => &[Self::Config, Self::Label, Self::Branch],
            Kind::Pr => &[Self::Diff, Self::Commit],
            Kind::Ci => &[Self::Job, Self::Log, Self::Usage],
            Kind::Thread => &[Self::Diff, Self::Code],
            Kind::Alert => &[Self::File],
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
