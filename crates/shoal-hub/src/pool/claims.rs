//! The pooled starts and CI jobs this machine claims, from a start's bid
//! or a job's claim until the hub settles its grant: a start's claim holds
//! its slot while the machine bids and prepares it, and a crash that cuts
//! the recording off records the task again. A job's claim stays while the
//! job waits here, which the machine may give back.
use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::hub::pool::PooledTask;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

use super::decide;

shoal_store::stored_record! {
    /// A pooled start or CI job this machine claims, at its step, which
    /// goes with the repository whose limit its slot counts toward.
    pub(crate) PoolClaimKind(Claimed) kind hub_pool_claims {
        const REFERENCES: &'static [Reference<Claimed>] = &[Reference::kind::<RepositoryKind>(
            "repository",
            |claimed| (claimed.repository.as_ref()).map(|repository| Key::new(repository.as_str())),
            OnRemove::Cascade,
        )];

        fn key(claimed: &Claimed) -> Key {
            Key::new(claimed.space.as_str())
        }

        fn space(claimed: &Claimed) -> Option<SpaceId> {
            Some(claimed.space.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = PoolClaimWriter;
    samples = tests::claims();
}

/// Where this machine's claim of a pooled start or CI job stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Its admission picked the task and it bids for it, holding room for
    /// it meanwhile.
    Bidding,
    /// It won the task and records its space.
    Claimed,
    /// It recorded the space and queued its launch, which stays this
    /// machine's own: a cancel of it here stands. Or it queued the CI job
    /// it won, which waits here in its room until admission starts it.
    Recorded,
    /// It queued the CI job in its space itself, without the hub, and the
    /// pool granted it the job as it reported it. The job waits here until
    /// admission starts it or this machine gives it back to the pool.
    Queued,
}

/// What a claim holds room for on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Work {
    /// A start, which holds an agent's slot.
    Start,
    /// A CI job, expected to use `memory` where its runner measured jobs
    /// like it.
    Job {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory: Option<u64>,
    },
    /// A space handed over, whose import the hub asks for and whose agent
    /// then starts in the agent's slot the claim holds.
    Handover,
}

impl Work {
    /// The work of `task`, granted without a bid, which says nothing of
    /// what a job uses.
    pub(super) fn of(task: &PooledTask) -> Self {
        match (task.job(), task.handover()) {
            (Some(_), _) => Self::Job { memory: None },
            (None, Some(_)) => Self::Handover,
            (None, None) => Self::Start,
        }
    }

    /// The work a claim that held room for `self` holds once the hub grants
    /// it `task`: the task's, a job's keeping the memory its bid expected.
    fn granted(self, task: &PooledTask) -> Self {
        match (self, Self::of(task)) {
            (job @ Self::Job { .. }, Self::Job { .. }) => job,
            (_, work) => work,
        }
    }
}

/// A pooled start or CI job this machine claimed.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Claimed {
    #[serde(rename = "space_id")]
    pub space: SpaceId,
    pub step: Step,
    pub work: Work,
    /// The repository whose limit the slot it holds counts toward.
    #[serde(
        rename = "repository_id",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub repository: Option<RepositoryId>,
    /// Whether this machine starts the task only by displacing running
    /// work, as its bid says; false for a claim no bid made.
    pub displaces: bool,
}

/// Record that this machine's admission picked the pooled task of `space`
/// in `repository`, of `work`, which it bids for, holding room for it
/// meanwhile, and starts only by displacing running work where it
/// `displaces`. A claim already recorded stays as it is.
pub(super) fn bid(
    tx: &Write<'_>,
    (space, repository): (&SpaceId, Option<&RepositoryId>),
    work: Work,
    displaces: bool,
) {
    if claimed(&tx.state(), space).is_none() {
        let claimed = Claimed {
            space: space.clone(),
            step: Step::Bidding,
            work,
            repository: repository.cloned(),
            displaces,
        };
        tx.put(&PoolClaimWriter::new(), claimed);
    }
}

/// Record that this machine claimed the task of `space`, of `work`, as the
/// hub granted it without a bid.
pub(super) fn claim(tx: &Write<'_>, space: &SpaceId, work: Work) {
    let claimed = Claimed {
        space: space.clone(),
        step: Step::Claimed,
        work,
        repository: None,
        displaces: false,
    };
    tx.put(&PoolClaimWriter::new(), claimed);
}

/// Record this machine's claim of `task`, which the hub granted it, and
/// return its step: a claim it lacked starts at `Claimed`, and a bid the
/// grant won moves on to it. The claim holds room for the task's work.
pub(super) fn grant(tx: &Write<'_>, task: &PooledTask) -> Step {
    let Some(kept) = claimed(&tx.state(), &task.space) else {
        claim(tx, &task.space, Work::of(task));
        return Step::Claimed;
    };
    let step = match kept.step {
        Step::Bidding => Step::Claimed,
        step => step,
    };
    let work = kept.work.granted(task);
    if (step, work) != (kept.step, kept.work) {
        tx.put(&PoolClaimWriter::new(), Claimed { step, work, ..kept });
    }
    step
}

/// Record that this machine claims the CI job it queued itself in `space`,
/// which the pool granted it, unless it records a claim of `space` already.
pub(super) fn keep_queued(tx: &Write<'_>, space: &SpaceId) {
    if claimed(&tx.state(), space).is_none() {
        let claimed = Claimed {
            space: space.clone(),
            step: Step::Queued,
            work: Work::Job { memory: None },
            repository: None,
            displaces: false,
        };
        tx.put(&PoolClaimWriter::new(), claimed);
    }
}

/// Record that the claim of `space`, if this machine records one, is at
/// `step`.
pub(super) fn set(tx: &Write<'_>, space: &SpaceId, step: Step) {
    if let Some(kept) = claimed(&tx.state(), space) {
        tx.put(&PoolClaimWriter::new(), Claimed { step, ..kept });
    }
}

fn claimed(state: &State, space: &SpaceId) -> Option<Claimed> {
    state
        .get::<PoolClaimKind>(&Key::new(space.as_str()))
        .cloned()
}

/// The step of this machine's claim of `space`, if it records one.
pub(super) fn step_of(state: &State, space: &SpaceId) -> Option<Step> {
    claimed(state, space).map(|claimed| claimed.step)
}

/// Whether this machine claims the start of `space`, which a crash may
/// have cut off before its launch was queued.
pub(super) fn start_unsettled(state: &State, space: &SpaceId) -> bool {
    claimed(state, space)
        .is_some_and(|claimed| claimed.work == Work::Start && claimed.step == Step::Claimed)
}

/// Forget the claim of `space`: its grant settled, or the start it was cut
/// off from runs again from the hub's grant.
pub(super) fn forget(tx: &Write<'_>, space: &SpaceId) {
    tx.remove(&PoolClaimWriter::new(), &Key::new(space.as_str()));
}

/// Forget every claim a machine in no hub forgets, as
/// [`decide::forgotten_without_hub`] says, whether any was.
pub(super) fn forget_without_hub(tx: &Write<'_>) -> bool {
    let forgotten: Vec<Claimed> = (all(&tx.state()).into_iter())
        .filter(|claimed| decide::forgotten_without_hub(claimed.step, claimed.work))
        .collect();
    for claimed in &forgotten {
        forget(tx, &claimed.space);
    }
    !forgotten.is_empty()
}

/// The spaces of the claims of starts at their first step, which a crash
/// may have cut off before their launch was queued.
pub(super) fn recording(state: &State) -> HashSet<SpaceId> {
    (at_step(state, Step::Claimed))
        .filter(|claimed| claimed.work == Work::Start)
        .map(|claimed| claimed.space.clone())
        .collect()
}

/// The claims whose bids have yet to settle.
pub(super) fn bidding(state: &State) -> Vec<Claimed> {
    at_step(state, Step::Bidding).cloned().collect()
}

fn at_step(state: &State, step: Step) -> impl Iterator<Item = &Claimed> + '_ {
    (state.all::<PoolClaimKind>()).filter(move |claimed| claimed.step == step)
}

/// Every claim this machine records.
pub(crate) fn all(state: &State) -> Vec<Claimed> {
    state.all::<PoolClaimKind>().cloned().collect()
}

#[cfg(test)]
mod tests;
