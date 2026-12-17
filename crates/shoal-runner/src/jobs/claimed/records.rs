use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_curves::Recording;
use shoal_daemon_base::run_usage::RunStop;
use shoal_forge_types::numbers::RunnerId;
use shoal_ids::{
    execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::rank::Band;
use shoal_store::jobs::StoredJob;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

use super::ClaimedJob;
use crate::jobs::costs::CURVE_STEP;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A job the runner claimed, which goes with the space it runs in: the
    /// job, what runs it and what it used.
    pub(crate) ClaimKind(StoredClaim) kind ci_job_claims {
        const REFERENCES: &'static [Reference<StoredClaim>] = &[
            Reference::kind::<shoal_store::space_records::SpaceKind>("space",
                |claim| Some(Key::new(claim.workspace_id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::kind::<RepositoryKind>(
                "repository",
                |claim| Some(Key::new(claim.repository_id.as_str())),
                OnRemove::Cascade,
            ),
        ];
        const UNIQUE: &'static [Index<StoredClaim>] = &[BY_WORKSPACE];

        fn key(claim: &StoredClaim) -> Key {
            Key::new(claim.id.as_str())
        }

        fn space(claim: &StoredClaim) -> Option<SpaceId> {
            Some(claim.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = ClaimWriter;
    samples = tests::claims();
}

/// The claim of each workspace, of which there is one at most.
const BY_WORKSPACE: Index<StoredClaim> = Index {
    name: "by_workspace",
    key: |claim| Some(Key::new(claim.workspace_id.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredClaim {
    id: QueueEntryId,
    /// The order the runner claimed it in, which no other claim takes.
    number: i64,
    repository_id: RepositoryId,
    workspace_id: SpaceId,
    job: StoredJob,
    handle: String,
    started_at: UnixTime,
    launched_at: Option<UnixTime>,
    execution_id: Option<ExecutionId>,
    runner_id: Option<RunnerId>,
    peak_memory: Option<u64>,
    curve: Recording,
    usage_recorded: bool,
    stop: Option<RunStop>,
    oom_killed: bool,
    taken: bool,
    may_use: Option<u64>,
    band: Option<Band>,
}

/// A job the runner claimed, with what its row keeps of its run.
pub struct Claim {
    pub job: ClaimedJob,
    /// When the runner claimed it.
    pub started_at: UnixTime,
    /// The most memory a sample saw its workspace use.
    pub peak_memory: Option<u64>,
    /// What the samples saw its workspace hold and use over time, from its
    /// claim.
    pub curve: Recording,
    /// Whether a run of it is kept for its job's cost, or discarded.
    pub usage_recorded: bool,
    /// What Shoal stopped its run for, once it did.
    pub stop: Option<RunStop>,
    /// Whether the kernel's OOM killer killed a process of it.
    pub oom_killed: bool,
    /// The bytes an idle machine let it use as its margin gave way to
    /// memory outside Shoal, none where its whole estimate fit.
    pub may_use: Option<u64>,
    /// The band it ranked in as admission let it start, none where a
    /// restart lost that before its claim.
    pub band: Option<Band>,
}

impl Claim {
    /// A claim of `job` at `now`, which nothing ran yet.
    pub fn new(job: ClaimedJob, now: UnixTime) -> Self {
        Self {
            job,
            started_at: now,
            peak_memory: None,
            curve: Recording::new(CURVE_STEP),
            usage_recorded: false,
            stop: None,
            oom_killed: false,
            may_use: None,
            band: None,
        }
    }

    fn stored(&self, number: i64) -> StoredClaim {
        let job = &self.job;
        StoredClaim {
            id: job.id.clone(),
            number,
            repository_id: job.repository_id.clone(),
            workspace_id: job.workspace_id.clone(),
            job: StoredJob::of(&job.job),
            handle: job.job.job.handle.clone(),
            started_at: self.started_at,
            launched_at: job.launched_at,
            execution_id: job.execution_id.clone(),
            runner_id: job.runner_id,
            peak_memory: self.peak_memory,
            curve: self.curve.clone(),
            usage_recorded: self.usage_recorded,
            stop: self.stop,
            oom_killed: self.oom_killed,
            taken: job.taken,
            may_use: self.may_use,
            band: self.band,
        }
    }
}

impl StoredClaim {
    fn claim(&self) -> Claim {
        Claim {
            job: ClaimedJob {
                id: self.id.clone(),
                repository_id: self.repository_id.clone(),
                workspace_id: self.workspace_id.clone(),
                execution_id: self.execution_id.clone(),
                launched_at: self.launched_at,
                job: self.job.clone().into_job(self.handle.clone()),
                runner_id: self.runner_id,
                taken: self.taken,
            },
            started_at: self.started_at,
            peak_memory: self.peak_memory,
            curve: self.curve.clone(),
            usage_recorded: self.usage_recorded,
            stop: self.stop,
            oom_killed: self.oom_killed,
            may_use: self.may_use,
            band: self.band,
        }
    }
}

/// The jobs the runner claimed, in the order it claimed them.
pub fn claims(state: &State) -> Vec<Claim> {
    let mut claims: Vec<&StoredClaim> = state.all::<ClaimKind>().collect();
    claims.sort_by_key(|claim| claim.number);
    claims.into_iter().map(StoredClaim::claim).collect()
}

pub fn get(state: &State, id: &QueueEntryId) -> Option<Claim> {
    (state.get::<ClaimKind>(&Key::new(id.as_str()))).map(StoredClaim::claim)
}

/// The workspaces of the jobs the runner claimed.
pub fn workspaces(state: &State) -> impl Iterator<Item = &SpaceId> {
    state.all::<ClaimKind>().map(|claim| &claim.workspace_id)
}

/// Forget the claim of the job that runs in the space `id`, which gives
/// way to the job's task space again.
pub fn forget_of(tx: &Write<'_>, id: &SpaceId) {
    let key = Key::new(id.as_str());
    let claimed: Vec<Key> = (tx.state().find::<ClaimKind>(&BY_WORKSPACE, &key))
        .map(|claim| Key::new(claim.id.as_str()))
        .collect();
    for key in &claimed {
        tx.remove(&ClaimWriter::new(), key);
    }
}

/// Record `claim` as a job the runner claimed.
pub fn add(tx: &Write<'_>, claim: &Claim) -> Result<()> {
    let writer = ClaimWriter::new();
    let number = shoal_store::kind_ids::next(tx, &writer);
    tx.put(&writer, claim.stored(number));
    Ok(())
}

/// Change the claimed job `id` with `change`, when the runner still
/// claims it.
pub fn amend(tx: &Write<'_>, id: &QueueEntryId, change: impl FnOnce(&mut Claim)) -> Result<()> {
    let state = tx.state();
    let Some(stored) = state.get::<ClaimKind>(&Key::new(id.as_str())) else {
        return Ok(());
    };
    let mut claim = stored.claim();
    change(&mut claim);
    tx.put(&ClaimWriter::new(), claim.stored(stored.number));
    Ok(())
}

#[cfg(test)]
mod tests;
