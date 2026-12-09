//! The starts and CI jobs that wait unplaced in the hub's pool until a
//! machine claims one, as the hub and its machines pass them. The pool's
//! row is such a task's only record until its claimer records it;
//! `docs/design/hub.md#the-pool` says why.
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_schedule::{placement::snapshot::Request, priority::Priority};

use super::{
    directory::{Listed, RepositoryOrigin, SpaceSummary},
    numbering::Revision,
    routing::Vouched,
};
use crate::{
    forge::items::reference::ItemRef,
    launches::Launch,
    list_status::ListStatus,
    model::{QueuedJob, SpaceTask},
    space_names::SpaceName,
    time::UnixTime,
};

/// A start that waits for a machine: the space it records once claimed,
/// what placement reads of it, what ranks it in a claimer's queue, and the
/// work it does there.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PooledTask {
    /// The space it runs in, which names it in the pool.
    pub space: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    /// The space above it, on any machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<SpaceId>,
    /// Its repository, as lists show it; none outside one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryOrigin>,
    /// The issues it links as assigned, which it counts as working.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<ItemRef>,
    /// Its profile as placement reads it, made on the machine that pooled
    /// it, its caller.
    pub request: Request,
    /// Its priority, which ranks it with a claimer's own entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// When it was first queued, which ranks it as an entry's arrival.
    pub queued_at: UnixTime,
    pub work: PooledWork,
    /// The user's logins the hub added to its issues' assignees, which its
    /// grant carries for the claimer to take on, as a moved space's
    /// package carries them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assignees: Vec<CarriedLogin>,
}

/// A user's login the hub added to an issue a pooled start links, which
/// the start's grant carries to its claimer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CarriedLogin {
    pub url: ItemRef,
    pub login: String,
}

impl PooledTask {
    /// This task at `priority`, which ranks it in the pool and which its
    /// start gives the space it records.
    pub fn at_priority(mut self, priority: Priority) -> Self {
        self.priority = Some(priority);
        if let Some(launch) = self.launch_mut() {
            launch.priority = Some(priority);
        }
        self
    }

    /// This task under `name`, which the space it records takes.
    pub fn named(mut self, name: SpaceName) -> Self {
        if let Some(launch) = self.launch_mut() {
            launch.name = Some(name.clone());
        }
        self.name = name;
        self
    }

    fn launch_mut(&mut self) -> Option<&mut Launch> {
        match &mut self.work {
            PooledWork::Start { launch, .. } => Some(launch),
            PooledWork::CiJob { .. } => None,
        }
    }

    /// The forge's job a pooled CI job runs; none for a start.
    pub fn job(&self) -> Option<&QueuedJob> {
        match &self.work {
            PooledWork::CiJob { job } => Some(job),
            PooledWork::Start { .. } => None,
        }
    }

    /// The task as the hub's directory lists it, under the hub's machine
    /// `hub`, which keeps its only record.
    pub fn listed(&self, hub: &MemberId, pooled_at: UnixTime) -> Listed {
        Listed {
            machine: hub.clone(),
            space: self.summary(),
            reported_at: pooled_at,
        }
    }

    /// The space the task records, as lists show it while it waits: a
    /// job's is a hidden task space, as on a machine.
    pub fn summary(&self) -> SpaceSummary {
        let (mode, task) = match &self.work {
            PooledWork::Start { launch, .. } => (launch.mode.clone(), None),
            PooledWork::CiJob { .. } => (None, Some(SpaceTask::CiJob)),
        };
        SpaceSummary {
            id: self.space.clone(),
            number: self.number,
            name: self.name.clone(),
            worktree: None,
            repository: self.repository.clone(),
            task,
            hidden: task.is_some(),
            parent: self.parent.clone(),
            mode,
            status: ListStatus::Queued,
            space_state: None,
            agent: false,
            running: None,
            stoppable: false,
            works: true,
            awaits_activity: false,
            own_agent: false,
            resumable: None,
            permissions: None,
            chat_modes: Vec::new(),
            progress: None,
            threads: Vec::new(),
            approvals: Vec::new(),
            unsent_since: None,
            items: (self.issues.iter())
                .map(|url| crate::model::OwnedItem {
                    url: url.clone(),
                    role: crate::model::ItemRole::Assigned,
                })
                .collect(),
            unfinished: None,
            pooled: true,
        }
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
    /// A forge's waiting CI job, which its claimer queues in the pooled
    /// space and runs there as its own.
    CiJob { job: Box<QueuedJob> },
}

/// A forge's CI job as the pool keys it: the origin of its repository, by
/// the key machines match repositories by, and the forge's handle of the
/// job, so every machine's report of it names one row.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub struct JobKey {
    pub origin: String,
    pub handle: String,
}

/// A machine's report of the CI jobs a repository's forge lists as waiting
/// for its runner, as one poll read the list.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct JobReport {
    /// The repository, by its origin, with the name its machine shows.
    pub repository: RepositoryOrigin,
    /// The pool's latest revision the machine heard in a reply to its job
    /// reports before the poll began: the pool's sightings and grants up to
    /// it came before the poll, so the report undoes only those. None until
    /// the machine has heard one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polled_after: Option<Revision>,
    /// The labels the poll asked for, so the list holds every waiting job
    /// whose labels are among them and no other.
    pub labels: Vec<String>,
    /// The handle of every job the list holds, including those the machine
    /// passed over and holds nothing more of.
    pub listed: Vec<String>,
    /// The jobs of `listed` the machine knows, with their runs.
    pub jobs: Vec<ReportedJob>,
    /// The pooled spaces the machine claims, as its hub link reads them
    /// with the report: a grant it holds neither as a job nor as a claim
    /// is lost, as when the reply that granted it never came.
    pub claimed: Vec<SpaceId>,
}

/// The pool's latest revision a machine heard in a reply to its job
/// reports, as the member it was of the hub that sent it: another hub's
/// revisions are of another sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeardRevision {
    pub machine: MemberId,
    pub revision: Revision,
}

/// What the hub's pool made of a machine's [`JobReport`].
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MergedJobs {
    /// The spaces of the jobs the machine queued itself that it drops, as
    /// the pool took them over or holds them in other spaces.
    pub dropped: Vec<SpaceId>,
    /// The pool's revision of the merge.
    pub merged_in: Revision,
}

/// A job the forge lists, with the space the reporting machine queued it
/// in, if any.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReportedJob {
    pub job: QueuedJob,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<LocalJob>,
}

/// A job a machine queued itself while it could not ask the hub.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LocalJob {
    pub space: SpaceId,
    pub number: SpaceNumber,
    /// Whether its admission let it start there, which keeps it on that
    /// machine; the pool takes over one that waits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub admitted: bool,
}

/// A pooled task as the hub lists it, with the grant it is under, if any.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PoolEntry {
    pub task: PooledTask,
    /// Since when it waits in the pool.
    pub pooled_at: UnixTime,
    /// The machine that claimed it and has yet to confirm that it recorded
    /// the space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<Grant>,
}

/// A machine's claim of a pooled task, which holds the task until that
/// machine confirms it recorded the space.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Grant {
    pub machine: MemberId,
    pub at: UnixTime,
}

/// The hub's answer to a command on a pooled space, which no machine
/// records yet: the space as the pool keeps it now, with its name before
/// a rename, or the name of the machine a start now went to.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PoolAnswer {
    pub space: Listed,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub granted_to: Option<String>,
}

impl TryFrom<crate::protocol::Body> for PoolAnswer {
    type Error = anyhow::Error;

    fn try_from(body: crate::protocol::Body) -> anyhow::Result<Self> {
        match body {
            crate::protocol::Body::PooledSpace(pooled) => Ok(*pooled),
            body => Err(body.unexpected("PooledSpace")),
        }
    }
}

/// A CI job a machine may claim, with how long it holds back its claim for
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

/// A pooled start a machine fits, as the hub offers it to that machine's
/// queue.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Offer {
    pub task: PooledTask,
    /// How many joined machines fit the task by what each last reported,
    /// which ranks it in a machine's queue: the fewer, the sooner.
    pub scarcity: u32,
}

/// How a machine's bid for a pooled task stands.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum BidOutcome {
    /// The hub granted the task to the bidder, which records its space
    /// until it confirms.
    Won { task: Box<PooledTask> },
    /// Another machine won the task, or it left the pool.
    Lost,
}

/// A message on the stream of the hub's pool: the pool changed, so a
/// machine reads its offers again.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct PoolChanged {
    /// Counts the changes since the hub started.
    pub revision: u64,
}

#[cfg(test)]
mod tests;
