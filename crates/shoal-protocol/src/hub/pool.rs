//! The tasks that wait unplaced in the hub's pool until a machine claims
//! one, as the hub and its machines pass them; `docs/design/hub.md#the-pool`
//! says why.
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_schedule::{placement::snapshot::Request, priority::Priority};

use super::routing::Vouched;
use crate::{launches::Launch, space_names::SpaceName, time::UnixTime};

/// A task that waits for a machine: what placement reads of it, what ranks
/// it in a claimer's queue, and the work it does there.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PooledTask {
    /// The space it runs in, which names it in the pool.
    pub space: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    /// Its profile as placement reads it, made on the machine that pooled
    /// it, its caller.
    pub request: Request,
    /// The only machine that may claim it, none where any may.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<MemberId>,
    /// Its priority, which ranks it with a claimer's own entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// When it was first queued, which ranks it as an entry's arrival.
    pub queued_at: UnixTime,
    pub work: PooledWork,
}

impl PooledTask {
    /// This task at `priority`, which ranks it in the pool and which its
    /// start gives the space it records.
    pub fn at_priority(mut self, priority: Priority) -> Self {
        self.priority = Some(priority);
        match &mut self.work {
            PooledWork::Start { launch, .. } => launch.priority = Some(priority),
        }
        self
    }
}

/// What a pooled task does on the machine that claims it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PooledWork {
    /// A start, as its caller's machine would forward it to another, under
    /// what that machine vouches for its caller.
    Start {
        launch: Box<Launch>,
        caller: Vouched,
    },
}

/// A pooled task as the hub lists it, with the machine whose record of it
/// waits and the claim it is under, if any.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PoolEntry {
    pub task: PooledTask,
    /// The machine whose record of the task waits for a claim.
    pub holder: MemberId,
    /// Since when it waits in the pool.
    pub pooled_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim: Option<Claim>,
    /// Whether its holder removed it, or cancelled its launch, after
    /// another machine claimed it, which that machine then ends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub withdrawn: bool,
    /// Whether its claimer started it, while its holder has yet to retire
    /// its record.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ended: bool,
}

/// The claim of a pooled task by the machine that prepares it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Claim {
    pub machine: MemberId,
    pub at: UnixTime,
}

/// A task a machine may claim, with how long it holds back its claim for
/// the machines placement ranks ahead of it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Claimable {
    pub task: PooledTask,
    pub delay_seconds: u64,
}

impl Claimable {
    pub fn delay(&self) -> Duration {
        Duration::from_secs(self.delay_seconds)
    }
}
