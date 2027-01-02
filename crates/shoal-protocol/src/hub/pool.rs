//! The pool's row is a task's only record until its claimer records it;
//! `docs/design/hub.md#the-pool` says why.

use crate::{placement::snapshot::Request, priority::Priority};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    bid_ids::BidId,
    firing_ids::FiringId,
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};

use super::{
    directory::{Listed, RepositoryOrigin, Resumable, SpaceSummary},
    numbering::Revision,
    routing::Vouched,
};
use crate::{
    forge::{ci::runner::JobLabels, items::reference::ItemRef},
    launches::Launch,
    list_status::ListStatus,
    model::{QueuedJob, SpaceTask},
    progress::{Blocker, Progress, RecordedBlocker},
    space_names::{SpaceName, SpaceSelector},
    time::UnixTime,
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PooledTask {
    pub space: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    pub parent: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryOrigin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<ItemRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planning: Option<ItemRef>,
    pub request: Request,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    pub queued_at: UnixTime,
    pub work: PooledWork,
    /// The user's logins the hub added to its issues' assignees, which its
    /// grant carries for the claimer to take on, as a moved space's
    /// package carries them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assignees: Vec<CarriedLogin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CarriedLogin {
    pub url: ItemRef,
    pub login: String,
}

impl PooledTask {
    pub fn blockers(&self) -> Vec<RecordedBlocker> {
        let PooledWork::Start { launch, edits, .. } = &self.work else {
            return Vec::new();
        };
        let mut seen = std::collections::BTreeSet::new();
        launch
            .blockers
            .iter()
            .filter(|target| seen.insert(*target))
            .filter_map(|target| target.parse::<Blocker>().ok())
            .map(|blocker| edits.recorded(&blocker))
            .collect()
    }

    pub fn progress(&self) -> Option<Progress> {
        let blockers = self.blockers();
        (!blockers.is_empty()).then_some(Progress {
            status: None,
            steps: Vec::new(),
            current: None,
            blockers,
            updated_at: self.queued_at,
        })
    }

    pub fn asked_at_once(&self) -> bool {
        matches!(
            self.work,
            PooledWork::Start {
                asked_at_once: true,
                ..
            }
        )
    }

    pub fn blocker_revision(&self) -> u64 {
        match &self.work {
            PooledWork::Start { edits, .. } => edits.revision,
            PooledWork::CiJob { .. } | PooledWork::Handover { .. } => 0,
        }
    }

    pub fn at_priority(mut self, priority: Priority) -> Self {
        self.priority = Some(priority);
        if let Some(launch) = self.launch_mut() {
            launch.priority = Some(priority);
        }
        self
    }

    pub fn named(mut self, name: SpaceName) -> Self {
        if let Some(launch) = self.launch_mut() {
            launch.name = Some(name.clone());
        }
        self.name = name;
        self
    }

    /// The space whose machine alone may run the start: the workspace a
    /// copy copies, which waited in the pool too as the copy was made.
    pub fn follows(&self) -> Option<&SpaceSelector> {
        match &self.work {
            PooledWork::Start { launch, .. } => launch.copy.as_ref()?.named(),
            PooledWork::CiJob { .. } | PooledWork::Handover { .. } => None,
        }
    }

    fn launch_mut(&mut self) -> Option<&mut Launch> {
        match &mut self.work {
            PooledWork::Start { launch, .. } => Some(launch),
            PooledWork::CiJob { .. } | PooledWork::Handover { .. } => None,
        }
    }

    /// The firing a trigger's pooled start came from.
    pub fn firing(&self) -> Option<&FiringId> {
        match &self.work {
            PooledWork::Start { launch, .. } => launch.carried_source()?.firing(),
            PooledWork::CiJob { .. } | PooledWork::Handover { .. } => None,
        }
    }

    pub fn job(&self) -> Option<&QueuedJob> {
        match &self.work {
            PooledWork::CiJob { job } => Some(job),
            PooledWork::Start { .. } | PooledWork::Handover { .. } => None,
        }
    }

    /// The machine a pooled hand-over's space leaves, and the rank its work
    /// keeps; none for any other task.
    pub fn handover(&self) -> Option<(&MemberId, &crate::rank::CarriedRank)> {
        match &self.work {
            PooledWork::Handover { from, rank } => Some((from, rank)),
            PooledWork::Start { .. } | PooledWork::CiJob { .. } => None,
        }
    }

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
            PooledWork::Handover { .. } => (None, None),
        };
        SpaceSummary {
            labels: match &self.work {
                PooledWork::Start { launch, .. } => launch.labels.clone(),
                PooledWork::CiJob { .. } | PooledWork::Handover { .. } => Default::default(),
            },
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
            watches: false,
            own_agent: false,
            resumable: None,
            permissions: None,
            chat_modes: Vec::new(),
            progress: self.progress(),
            threads: Vec::new(),
            approvals: Vec::new(),
            unsent_since: None,
            planning: self.planning.clone(),
            items: (self.issues.iter())
                .map(|url| crate::model::OwnedItem {
                    url: url.clone(),
                    role: crate::model::ItemRole::Assigned,
                })
                .collect(),
            unfinished: None,
            pooled: true,
            priority: self.priority,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PooledWork {
    /// A start, as its caller's machine would forward it to another, under
    /// what that machine vouches for its caller.
    Start {
        launch: Box<Launch>,
        #[serde(default)]
        edits: Box<BlockerEdits>,
        caller: Vouched,
        /// Whether the user had the hub grant it at once, rather than a
        /// machine win it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        asked_at_once: bool,
    },
    CiJob {
        job: Box<QueuedJob>,
    },
    /// A space the machine `from` handed over, or the hub took over from it,
    /// whose heavy agent waits for a machine to win it. The hub keeps its
    /// package, which the winner imports, and its work keeps `rank`.
    Handover {
        from: MemberId,
        rank: crate::rank::CarriedRank,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlockerEdits {
    pub revision: u64,
    pub reasons: std::collections::BTreeMap<String, String>,
    pub ignored_dependencies: std::collections::BTreeSet<String>,
}

impl BlockerEdits {
    pub fn recorded(&self, blocker: &Blocker) -> RecordedBlocker {
        let kind = blocker.kind();
        let target = blocker.to_string();
        let reason = self
            .reasons
            .get(&target)
            .cloned()
            .unwrap_or_else(|| "holds the launch".into());
        RecordedBlocker {
            kind,
            name: target.clone(),
            target,
            reason,
            lookup_failed: None,
        }
    }
}

/// A forge's CI job as the pool keys it: the origin of its repository, by
/// the key machines match repositories by, and the forge's handle of the
/// job, so every machine's report of it names one row.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub struct JobKey {
    pub origin: crate::repository::OriginKey,
    pub handle: String,
}

/// What a CI job needs at least, as protection stopping a run of it on a
/// machine of the hub showed: the run it belongs to, its name, the labels
/// it asked for, and the bytes its rerun's estimate starts from on every
/// machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JobLowerBound {
    pub run: ItemRef,
    pub name: String,
    pub labels: JobLabels,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct JobReport {
    pub repository: RepositoryOrigin,
    /// The pool's latest revision the machine heard in a reply to its job
    /// reports before the poll began: the pool's sightings and grants up to
    /// it came before the poll, so the report undoes only those. None until
    /// the machine has heard one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polled_after: Option<Revision>,
    /// The labels the machine's runner takes jobs on. The poll asked for
    /// their names, so the list holds every waiting job whose labels are
    /// among them and no other.
    pub labels: crate::model::RunnerLabels,
    /// The handle of every job the list holds, including those the machine
    /// passed over and holds nothing more of.
    pub listed: Vec<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MergedJobs {
    /// The spaces of the jobs the machine queued itself that it drops, as
    /// the pool took them over or holds them in other spaces.
    pub dropped: Vec<SpaceId>,
    pub merged_in: Revision,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReportedJob {
    pub job: QueuedJob,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<LocalJob>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LocalJob {
    pub space: SpaceId,
    pub number: SpaceNumber,
    /// Whether its admission let it start there, which keeps it on that
    /// machine; the pool takes over one that waits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub admitted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PoolEntry {
    pub task: PooledTask,
    pub pooled_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<Grant>,
    /// Whether `shoal stop` keeps it from every claim until `shoal resume`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
}

impl PoolEntry {
    /// Its space as the directory lists it under the hub's machine `hub`:
    /// a waiting start as one a stop takes, a stopped one as one a resume
    /// takes.
    pub fn listed(&self, hub: &MemberId) -> Listed {
        let mut listed = self.task.listed(hub, self.pooled_at);
        let space = &mut listed.space;
        if self.stopped {
            space.status = ListStatus::Stopped;
            space.resumable = Some(Resumable::Saved);
        } else {
            space.stoppable = self.task.job().is_none();
        }
        listed
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Grant {
    pub machine: MemberId,
    pub at: UnixTime,
    /// The machine's bid that won it; none where the user or the machine's
    /// own report of the job gave it the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bid: Option<BidId>,
}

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

/// A pooled start or CI job a machine takes, as the hub offers it to that
/// machine's queue.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Offer {
    pub task: PooledTask,
    /// How many joined machines take the task by what each last reported,
    /// which ranks it in a machine's queue: the fewer, the sooner.
    pub scarcity: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum BidOutcome {
    /// The hub granted the task to the bidder, which records its space
    /// until it confirms.
    Won {
        task: Box<PooledTask>,
        /// The bid the grant names, as [`Grant::bid`] does.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bid: Option<BidId>,
    },
    Lost,
}

/// A message on the stream of the hub's pool: the pool changed, so a
/// machine reads its offers again.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct PoolChanged {
    pub revision: u64,
}

#[cfg(test)]
mod tests;
