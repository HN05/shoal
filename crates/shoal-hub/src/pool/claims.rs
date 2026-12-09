//! The pooled starts and CI jobs this machine claims, from a start's bid
//! or a job's claim until the hub settles its grant: a start's claim holds
//! its slot while the machine bids and prepares it, and a crash that cuts
//! the recording off records the task again. A job's claim stays while the
//! job waits here, which the machine may give back.
use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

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
    /// Its admission picked the start and it bids for it, holding a slot
    /// for it meanwhile.
    Bidding,
    /// It won the start and records its space.
    Claimed,
    /// It recorded the space and queued its launch, which stays this
    /// machine's own: a cancel of it here stands.
    Recorded,
    /// It queued the CI job in its space, which waits here until admission
    /// starts it or this machine gives it back to the pool.
    Queued,
}

/// A pooled start or CI job this machine claimed.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Claimed {
    #[serde(rename = "space_id")]
    pub space: SpaceId,
    pub step: Step,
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

/// Record that this machine's admission picked the start of `space` in
/// `repository`, which it bids for, holding a slot for it meanwhile, and
/// starts only by displacing running work where it `displaces`. A claim
/// already recorded stays as it is.
pub(super) fn bid(
    tx: &Write<'_>,
    space: &SpaceId,
    repository: Option<&RepositoryId>,
    displaces: bool,
) {
    if claimed(&tx.state(), space).is_none() {
        let claimed = Claimed {
            space: space.clone(),
            step: Step::Bidding,
            repository: repository.cloned(),
            displaces,
        };
        tx.put(&PoolClaimWriter::new(), claimed);
    }
}

/// Record that this machine claimed the start of `space`, as the hub
/// granted it.
pub(super) fn claim(tx: &Write<'_>, space: &SpaceId) {
    put(tx, space, Step::Claimed);
}

/// Record that this machine claims the CI job it queued itself in `space`,
/// which the pool granted it, unless it records a claim of `space` already.
pub(super) fn keep_queued(tx: &Write<'_>, space: &SpaceId) {
    if claimed(&tx.state(), space).is_none() {
        put(tx, space, Step::Queued);
    }
}

/// Record that the claim of `space`, if this machine records one, is at
/// `step`.
pub(super) fn set(tx: &Write<'_>, space: &SpaceId, step: Step) {
    if claimed(&tx.state(), space).is_some() {
        put(tx, space, step);
    }
}

/// Keep the claim of `space` at `step`, with the repository it holds a
/// slot in and what its bid said, if any.
fn put(tx: &Write<'_>, space: &SpaceId, step: Step) {
    let kept = claimed(&tx.state(), space);
    let claimed = Claimed {
        space: space.clone(),
        step,
        repository: kept.as_ref().and_then(|claimed| claimed.repository.clone()),
        displaces: kept.is_some_and(|claimed| claimed.displaces),
    };
    tx.put(&PoolClaimWriter::new(), claimed);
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

/// Forget the claim of `space`: its grant settled, or the start it was cut
/// off from runs again from the hub's grant.
pub(super) fn forget(tx: &Write<'_>, space: &SpaceId) {
    tx.remove(&PoolClaimWriter::new(), &Key::new(space.as_str()));
}

/// Forget every claim at its bid, whether any was, as a machine in no hub
/// does: no hub grants them.
pub(super) fn forget_bidding(tx: &Write<'_>) -> bool {
    let bidding = bidding(&tx.state());
    for claimed in &bidding {
        forget(tx, &claimed.space);
    }
    !bidding.is_empty()
}

/// The spaces of the claims at their first step, which a crash may have cut
/// off before their launch was queued.
pub(super) fn recording(state: &State) -> HashSet<SpaceId> {
    (at_step(state, Step::Claimed))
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
