use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Section;

/// A kind of lease, which `leases` holds with the others and its own
/// section alone, such as `ports`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LeaseKind {
    Ports,
    Sims,
    Containers,
    Resources,
    Repos,
    Secrets,
}

/// How a path names one lease of a kind after its section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseNaming {
    /// The section is the lease, as a workspace has one Compose project.
    Alone,
    /// By its name, as in `ports/web`.
    Name,
    /// By its pool, then its name in the pool, as in
    /// `resources/devices/tests`. The pool alone names each lease in it.
    PoolAndName,
}

/// A value of one lease, such as the `number` of `ports/web`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LeaseField {
    Number,
    Env,
    Device,
    Runtime,
    Udid,
    Member,
    Mode,
    Path,
    State,
    Reason,
}

impl LeaseKind {
    pub const ALL: [Self; 6] = [
        Self::Ports,
        Self::Sims,
        Self::Containers,
        Self::Resources,
        Self::Repos,
        Self::Secrets,
    ];

    pub const fn section(self) -> Section {
        match self {
            Self::Ports => Section::Ports,
            Self::Sims => Section::Sims,
            Self::Containers => Section::Containers,
            Self::Resources => Section::Resources,
            Self::Repos => Section::Repos,
            Self::Secrets => Section::Secrets,
        }
    }

    /// The kind whose leases alone `section` holds.
    pub fn of(section: Section) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.section() == section)
    }

    pub const fn naming(self) -> LeaseNaming {
        match self {
            Self::Containers => LeaseNaming::Alone,
            Self::Ports | Self::Sims | Self::Secrets => LeaseNaming::Name,
            Self::Resources | Self::Repos => LeaseNaming::PoolAndName,
        }
    }

    pub const fn fields(self) -> &'static [LeaseField] {
        match self {
            Self::Ports => &[LeaseField::Number, LeaseField::Env, LeaseField::Reason],
            Self::Sims => &[
                LeaseField::Device,
                LeaseField::Runtime,
                LeaseField::Udid,
                LeaseField::State,
                LeaseField::Reason,
            ],
            Self::Containers => &[],
            Self::Resources => &[LeaseField::Member, LeaseField::Mode, LeaseField::Reason],
            Self::Repos => &[LeaseField::Path, LeaseField::Reason],
            Self::Secrets => &[LeaseField::State, LeaseField::Reason],
        }
    }
}

impl LeaseNaming {
    /// How many words after the section name one lease.
    pub const fn words(self) -> usize {
        match self {
            Self::Alone => 0,
            Self::Name => 1,
            Self::PoolAndName => 2,
        }
    }
}

impl LeaseField {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Env => "env",
            Self::Device => "device",
            Self::Runtime => "runtime",
            Self::Udid => "udid",
            Self::Member => "member",
            Self::Mode => "mode",
            Self::Path => "path",
            Self::State => "state",
            Self::Reason => "reason",
        }
    }
}

impl fmt::Display for LeaseKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.section().fmt(f)
    }
}

impl fmt::Display for LeaseField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

#[cfg(test)]
mod tests;
