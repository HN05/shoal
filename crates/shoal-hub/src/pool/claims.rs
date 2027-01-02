use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{bid_ids::BidId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::hub::pool::PooledTask;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

use super::decide;

shoal_store::stored_record! {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// It holds room for the task while its bid waits for an answer.
    Bidding,
    /// Its bid's answer did not come in time, so it holds no room. The claim
    /// keeps this machine from bidding again until the hub says how the bid
    /// ended.
    Expired,
    Claimed,
    /// It gives its unstarted grant back, which holds no room and starts
    /// nothing here any more, until the hub has it.
    Returning,
    /// A queued launch stays this machine's own, so a cancel of it here
    /// stands.
    Recorded,
    Queued,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Work {
    Start,
    LightStart,
    Job {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory: Option<u64>,
    },
    /// A space handed over, whose import the hub asks for and whose agent
    /// then starts in the agent's slot the claim holds.
    Handover,
}

impl Work {
    pub(super) fn of(task: &PooledTask) -> Self {
        match (task.job(), task.handover()) {
            (Some(_), _) => Self::Job { memory: None },
            (None, Some(_)) => Self::Handover,
            (None, None) => Self::Start,
        }
    }

    fn granted(self, task: &PooledTask) -> Self {
        match (self, Self::of(task)) {
            (job @ Self::Job { .. }, Self::Job { .. }) => job,
            (Self::LightStart, Self::Start) => Self::LightStart,
            (_, work) => work,
        }
    }

    /// Whether it is an agent's start, light or not.
    pub fn is_start(self) -> bool {
        matches!(self, Self::Start | Self::LightStart)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Claimed {
    #[serde(rename = "space_id")]
    pub space: SpaceId,
    pub step: Step,
    pub work: Work,
    #[serde(
        rename = "repository_id",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub repository: Option<RepositoryId>,
    pub blocker_revision: u64,
    /// The bid that made the claim, or the one the hub's grant names; none
    /// where no bid did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bid: Option<BidId>,
    /// Whether the user had the hub grant it at once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked_at_once: bool,
}

pub(super) fn bid(
    tx: &Write<'_>,
    (space, repository): (&SpaceId, Option<&RepositoryId>),
    blocker_revision: u64,
    work: Work,
    bid: BidId,
) {
    if claimed(&tx.state(), space).is_none() {
        let claimed = Claimed {
            space: space.clone(),
            step: Step::Bidding,
            work,
            repository: repository.cloned(),
            blocker_revision,
            bid: Some(bid),
            asked_at_once: false,
        };
        tx.put(&PoolClaimWriter::new(), claimed);
    }
}

#[cfg(test)]
pub(super) fn claim(tx: &Write<'_>, space: &SpaceId, work: Work) {
    tx.put(&PoolClaimWriter::new(), won(space, work));
}

fn won(space: &SpaceId, work: Work) -> Claimed {
    Claimed {
        space: space.clone(),
        step: Step::Claimed,
        work,
        repository: None,
        blocker_revision: 0,
        bid: None,
        asked_at_once: false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Taken {
    Held(Step),
    /// The grant came after its bid's room was given up, so the task must
    /// pass admission again before it starts here.
    Late,
    Returning,
}

/// A grant can arrive before the timer or restart worker writes the
/// expiry. Settle that race in the same transaction as the grant.
fn at_grant(tx: &Write<'_>, space: &SpaceId, live: &HashSet<BidId>) -> Option<Claimed> {
    let mut kept = claimed(&tx.state(), space)?;
    if kept.step == Step::Bidding && !kept.bid.as_ref().is_some_and(|id| live.contains(id)) {
        kept.step = Step::Expired;
        tx.put(&PoolClaimWriter::new(), kept.clone());
    }
    Some(kept)
}

/// Record that the hub granted this machine `task` to its bid `bid`, or to
/// no bid, as where the user asked for it here. A bid's own grant takes over
/// the bid's room only while that is held.
pub(super) fn grant(
    tx: &Write<'_>,
    task: &PooledTask,
    bid: Option<&BidId>,
    live: &HashSet<BidId>,
) -> Taken {
    let kept = at_grant(tx, &task.space, live);
    let (granted, taken) = granted(kept.clone(), task, bid);
    if kept.as_ref() != Some(&granted) {
        tx.put(&PoolClaimWriter::new(), granted);
    }
    taken
}

fn granted(kept: Option<Claimed>, task: &PooledTask, bid: Option<&BidId>) -> (Claimed, Taken) {
    let Some(kept) = kept else {
        let unheld = Claimed {
            bid: bid.cloned(),
            asked_at_once: task.asked_at_once(),
            ..won(&task.space, Work::of(task))
        };
        return match bid {
            None => (unheld, Taken::Held(Step::Claimed)),
            // Its claim is gone, and any room it held with it.
            Some(_) => {
                let step = Step::Expired;
                (Claimed { step, ..unheld }, Taken::Late)
            }
        };
    };
    if kept.step == Step::Returning && kept.bid.as_ref() == bid {
        return (kept, Taken::Returning);
    }
    if kept.step == Step::Expired && kept.bid.as_ref() == bid && !task.asked_at_once() {
        return (kept, Taken::Late);
    }
    let step = match kept.step {
        Step::Bidding | Step::Expired | Step::Returning => Step::Claimed,
        step => step,
    };
    let granted = Claimed {
        step,
        work: kept.work.granted(task),
        bid: bid.cloned(),
        asked_at_once: task.asked_at_once(),
        ..kept
    };
    (granted, Taken::Held(step))
}

/// Record that the bid `bid` for `task` won, as [`grant`] does with the grant
/// `granted` names; none where the claim is of another bid or gone, whose
/// room an old answer must not touch.
pub(super) fn win(
    tx: &Write<'_>,
    (task, bid): (&PooledTask, &BidId),
    granted: Option<&BidId>,
    live: &HashSet<BidId>,
) -> Option<Taken> {
    let kept = claimed(&tx.state(), &task.space)?;
    (kept.bid.as_ref() == Some(bid)).then(|| grant(tx, task, granted, live))
}

/// Give up the room the claim of `space` holds for its bid `bid`, whose
/// outcome stays unknown. Returns whether it still held it.
pub(super) fn expire(tx: &Write<'_>, space: &SpaceId, bid: Option<&BidId>) -> bool {
    let bidding = claimed(&tx.state(), space)
        .filter(|kept| kept.step == Step::Bidding && kept.bid.as_ref() == bid);
    if let Some(kept) = bidding.clone() {
        let step = Step::Expired;
        tx.put(&PoolClaimWriter::new(), Claimed { step, ..kept });
    }
    bidding.is_some()
}

pub(super) fn readmit(tx: &Write<'_>, task: &PooledTask, work: Work) {
    if let Some(kept) = claimed(&tx.state(), &task.space)
        && kept.step == Step::Expired
    {
        let readmitted = Claimed {
            step: Step::Claimed,
            work: work.granted(task),
            ..kept
        };
        tx.put(&PoolClaimWriter::new(), readmitted);
    }
}

pub(super) fn lose(tx: &Write<'_>, space: &SpaceId, bid: Option<&BidId>) {
    let lost = claimed(&tx.state(), space).is_some_and(|kept| {
        matches!(kept.step, Step::Bidding | Step::Expired) && kept.bid.as_ref() == bid
    });
    if lost {
        forget(tx, space);
    }
}

pub(super) fn keep_queued(tx: &Write<'_>, space: &SpaceId) {
    if claimed(&tx.state(), space).is_none() {
        let claimed = Claimed {
            space: space.clone(),
            step: Step::Queued,
            work: Work::Job { memory: None },
            repository: None,
            blocker_revision: 0,
            bid: None,
            asked_at_once: false,
        };
        tx.put(&PoolClaimWriter::new(), claimed);
    }
}

pub(super) fn set(tx: &Write<'_>, space: &SpaceId, step: Step) {
    if let Some(kept) = claimed(&tx.state(), space) {
        tx.put(&PoolClaimWriter::new(), Claimed { step, ..kept });
    }
}

pub(super) fn claimed(state: &State, space: &SpaceId) -> Option<Claimed> {
    state
        .get::<PoolClaimKind>(&Key::new(space.as_str()))
        .cloned()
}

pub(super) fn step_of(state: &State, space: &SpaceId) -> Option<Step> {
    claimed(state, space).map(|claimed| claimed.step)
}

pub(super) fn bid_of(state: &State, space: &SpaceId) -> Option<BidId> {
    claimed(state, space)?.bid
}

pub(super) fn work_of(state: &State, space: &SpaceId) -> Option<Work> {
    claimed(state, space).map(|claimed| claimed.work)
}

/// Record this machine's claim of `space`, if it records one, as a won
/// hand-over's, whatever its bid's answer said so far, returning the claim
/// where its bid's room is gone and the space did not `arrive` here yet.
pub(super) fn win_handover(
    tx: &Write<'_>,
    space: &SpaceId,
    arrived: bool,
    live: &HashSet<BidId>,
) -> Option<Claimed> {
    let kept = at_grant(tx, space, live)?;
    if matches!(kept.step, Step::Expired | Step::Returning) && !arrived {
        return Some(kept);
    }
    let won = Claimed {
        step: Step::Claimed,
        work: Work::Handover,
        ..kept
    };
    tx.put(&PoolClaimWriter::new(), won);
    None
}

pub(super) fn start_unsettled(state: &State, space: &SpaceId) -> bool {
    claimed(state, space)
        .is_some_and(|claimed| claimed.work.is_start() && claimed.step == Step::Claimed)
}

pub(super) fn forget(tx: &Write<'_>, space: &SpaceId) {
    tx.remove(&PoolClaimWriter::new(), &Key::new(space.as_str()));
}

pub(super) fn forget_without_hub(tx: &Write<'_>) -> bool {
    let forgotten: Vec<Claimed> = (all(&tx.state()).into_iter())
        .filter(|claimed| decide::forgotten_without_hub(claimed.step, claimed.work))
        .collect();
    for claimed in &forgotten {
        forget(tx, &claimed.space);
    }
    !forgotten.is_empty()
}

pub(super) fn recording(state: &State) -> HashSet<SpaceId> {
    (at_step(state, Step::Claimed))
        .filter(|claimed| claimed.work.is_start())
        .map(|claimed| claimed.space.clone())
        .collect()
}

pub(super) fn bidding(state: &State) -> Vec<Claimed> {
    at_step(state, Step::Bidding).cloned().collect()
}

pub(super) fn expired(state: &State) -> Vec<Claimed> {
    at_step(state, Step::Expired).cloned().collect()
}

fn at_step(state: &State, step: Step) -> impl Iterator<Item = &Claimed> + '_ {
    (state.all::<PoolClaimKind>()).filter(move |claimed| claimed.step == step)
}

pub(crate) fn all(state: &State) -> Vec<Claimed> {
    state.all::<PoolClaimKind>().cloned().collect()
}

#[cfg(test)]
mod tests;
