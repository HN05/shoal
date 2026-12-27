use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::priority::Priority;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QueueRank {
    pub priority: Priority,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority_from: Option<InheritedRank>,
    pub tier: Tier,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_from: Option<InheritedRank>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_areas: Vec<SharedArea>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Last>,
}

/// Work that ranks after every priority while no waiting work needs it,
/// and starts only in memory nothing else takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Last {
    SeedBuild,
}

/// An area a launch shares. Each of `spaces` is a space's number, or its
/// name when it has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SharedArea {
    pub area: String,
    pub spaces: Vec<String>,
}

/// `docs/reference/queue.md` defines each tier. The variants keep their
/// order: a later tier starts first.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Conflicting,
    New,
    Started,
    Finishing,
    Checking,
    Merging,
}

/// What ranks a space's work in a queue, carried with the space to another
/// machine, so a hand-over through the hub's pool keeps its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CarriedRank {
    /// The priority set on the space or mapped from its issue's labels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// Its own tier, before it takes rank from waiting work.
    pub tier: Tier,
    /// When the space was created, which orders it within its tier.
    pub created_at: crate::time::UnixTime,
}

/// The variants keep their order, lowest first: work takes memory only from
/// work of a lower band.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    Unranked,
    Ranked {
        priority: Priority,
        tier: Tier,
    },
    /// A running seed build, which protection stops after every space's
    /// work.
    First,
}

impl QueueRank {
    /// Its band: none for work that ranks last, which takes memory from no
    /// running work.
    pub fn band(&self) -> Band {
        match self.last {
            Some(_) => Band::Unranked,
            None => Band::Ranked {
                priority: self.priority,
                tier: self.tier,
            },
        }
    }
}

/// The work an entry took part of its rank from. `from` is its space's
/// number, a queued launch's name, or a command such as `shoal run lint`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InheritedRank {
    pub from: String,
    pub dependency: Dependency,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Dependency {
    Blocked,
    Parent,
    Thread,
    Stacked,
    Lease,
    Serves,
    Lock,
    Cache,
    Probe,
}

#[cfg(test)]
mod tests;
