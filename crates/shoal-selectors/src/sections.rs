use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Kind, LeaseKind};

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
    Ports,
    Sims,
    Containers,
    Resources,
    Repos,
    Secrets,
    /// What a space's configuration offers to lease.
    Catalog,
    /// The recorded requests for clean simulators.
    History,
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
    pub const ALL: [Self; 27] = [
        Self::Progress,
        Self::Blockers,
        Self::Log,
        Self::Diff,
        Self::Conflicts,
        Self::Edits,
        Self::Checkpoints,
        Self::Files,
        Self::Leases,
        Self::Ports,
        Self::Sims,
        Self::Containers,
        Self::Resources,
        Self::Repos,
        Self::Secrets,
        Self::Catalog,
        Self::History,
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
            Self::Ports => "ports",
            Self::Sims => "sims",
            Self::Containers => "containers",
            Self::Resources => "resources",
            Self::Repos => "repos",
            Self::Secrets => "secrets",
            Self::Catalog => "catalog",
            Self::History => "history",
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
    /// `checkpoints/3` do, where the rest of a path is one entry's name;
    /// none for a section without such entries.
    pub const fn entries(self) -> Option<&'static str> {
        match self {
            Self::Files | Self::Branches | Self::Jobs => Some("name"),
            Self::Checkpoints | Self::Edits => Some("number"),
            Self::Catalog | Self::History => Some("kind"),
            _ => None,
        }
    }

    /// Whether Shoal's own records hold its named entries, so naming them
    /// asks neither the forge nor Git.
    pub const fn entries_recorded(self) -> bool {
        matches!(
            self,
            Self::Files
                | Self::Checkpoints
                | Self::Edits
                | Self::Ports
                | Self::Sims
                | Self::Resources
                | Self::Repos
                | Self::Secrets
        )
    }

    pub fn of_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.word() == word)
    }

    /// The sections an overview of an entity of `kind` lists, in their
    /// order. `leases` stands for the section of each kind of lease.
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

impl Section {
    /// Every section a path names after an entity of `kind`: those its
    /// overview lists, then the parts of `leases` and what a space or a
    /// machine records of leases beyond those held.
    pub fn named(kind: Kind) -> Vec<Self> {
        let listed = Self::of(kind);
        let parts = (LeaseKind::ALL.into_iter())
            .filter(|_| listed.contains(&Self::Leases))
            .map(LeaseKind::section);
        let beyond: &[Self] = match kind {
            Kind::Space => &[Self::Catalog, Self::History],
            Kind::Machine => &[Self::History],
            _ => &[],
        };
        (listed.iter().copied())
            .chain(parts)
            .chain(beyond.iter().copied())
            .collect()
    }

    pub fn held_by(self, kind: Kind) -> bool {
        Self::named(kind).contains(&self)
    }
}

impl fmt::Display for Section {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

#[cfg(test)]
mod tests;
