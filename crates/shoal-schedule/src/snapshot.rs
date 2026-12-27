use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashMap},
};

use shoal_protocol::{
    priority::Priority,
    rank::{Dependency, Tier},
};

use crate::{run_order::RunPlace, stopping::Running, warmth::AwaitedWarming};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_time::UnixTime;

#[derive(Debug, Default)]
pub struct Snapshot {
    pub entries: Vec<Entry>,
    pub spaces: HashMap<SpaceId, Space>,
    pub edges: Vec<Edge>,
    pub occupied: HashMap<RepositoryId, Occupied>,
    pub running: Running,
    /// The waits for admitted commands that carry rank: those between
    /// admitted commands, as [`crate::dependencies::Effects::carried`] lists
    /// them, and those of waiting work for the exclusive caches they hold.
    pub command_waits: Vec<CommandWait>,
}

/// Work that waits for a command, which so ranks at least as high.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandWait {
    pub waiter: CommandRef,
    pub holder: CommandRef,
    pub dependency: Dependency,
}

/// A command, which ranks with its space unless it takes rank from work that
/// waits for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRef {
    pub id: QueueEntryId,
    /// None for a seed build.
    pub space: Option<SpaceId>,
    pub label: String,
}

/// The areas a repository's workspaces occupy, each with the workspaces
/// holding it.
pub type Occupied = BTreeMap<String, Vec<SpaceId>>;

#[derive(Debug)]
pub struct Entry {
    pub id: QueueEntryId,
    pub name: String,
    /// The priority a launch was queued with, which ranks it while it has
    /// no space or its space has none of its own.
    pub priority: Option<Priority>,
    pub work: Work,
    /// When it first arrived, which a command keeps when it runs again or
    /// asks a restarted daemon again, and a CI job when the hub's pool
    /// grants it.
    pub queued_at: UnixTime,
    /// Its place among the entries by arrival.
    pub arrival: usize,
    pub repository: Option<RepositoryId>,
    pub areas: Vec<String>,
    /// How many machines of the hub could start it: [`PINNED`] for this
    /// machine's own entry, and for a pooled start how many joined
    /// machines fit it.
    pub scarcity: u32,
    /// The warmings of its repository's caches, queued or running, that would
    /// bring it build inputs no snapshot has and that its patience still
    /// allows for.
    pub awaits: Vec<AwaitedWarming>,
}

pub const PINNED: u32 = 1;

impl Entry {
    pub(crate) fn agent_node(&self) -> Option<Node> {
        match &self.work {
            Work::Launch { space: Some(space) } | Work::Restore { space } => {
                Some(Node::Space(space.clone()))
            }
            Work::Launch { space: None } => Some(Node::Entry(self.id.clone())),
            Work::Job { .. } | Work::OneShot { .. } | Work::SeedBuild { .. } => None,
        }
    }
}

#[derive(Debug)]
pub enum Work {
    Launch {
        space: Option<SpaceId>,
    },
    Restore {
        space: SpaceId,
    },
    Job {
        tier: Tier,
        spaces: Vec<SpaceId>,
        run: Option<RunPlace>,
        default_branch: bool,
    },
    /// A review the daemon left running has no space.
    OneShot {
        space: Option<SpaceId>,
    },
    /// The warming of a cache of its repository.
    SeedBuild {
        cache: String,
    },
}

#[derive(Debug, Clone)]
pub struct Space {
    pub label: String,
    /// The priority set on it, else the highest its issue's labels map to;
    /// it has the default without one.
    pub priority: Option<Priority>,
    /// Before it inherits from waiting work.
    pub tier: Tier,
    pub steps: Steps,
    pub created_at: UnixTime,
    /// Whether its preparation has yet to create a worktree that starts
    /// from its repository's seed.
    pub awaits_seed: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Steps {
    pub done: usize,
    pub total: usize,
}

impl Steps {
    pub(crate) fn cmp_share(self, other: Self) -> Ordering {
        let share = |steps: Self, by: Self| steps.done * by.total.max(1);
        share(self, other).cmp(&share(other, self))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Node {
    Space(SpaceId),
    Entry(QueueEntryId),
}

/// `waiting` waits on `on`, so `on` ranks at least as high as what the
/// edge carries.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Edge {
    pub waiting: Node,
    pub on: Node,
    pub dependency: Dependency,
    pub carries: Carries,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Carries {
    Rank,
    /// Only a priority its space has of its own or was passed, as a chat
    /// passes to its children.
    SetPriority,
}
