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
    Bidding,
    Claimed,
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
    pub displaces: bool,
    /// Whether the user had the hub grant it at once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked_at_once: bool,
}

pub(super) fn bid(
    tx: &Write<'_>,
    (space, repository): (&SpaceId, Option<&RepositoryId>),
    blocker_revision: u64,
    work: Work,
    displaces: bool,
) {
    if claimed(&tx.state(), space).is_none() {
        let claimed = Claimed {
            space: space.clone(),
            step: Step::Bidding,
            work,
            repository: repository.cloned(),
            blocker_revision,
            displaces,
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
        displaces: false,
        asked_at_once: false,
    }
}

pub(super) fn grant(tx: &Write<'_>, task: &PooledTask) -> Step {
    let kept = claimed(&tx.state(), &task.space);
    let granted = match kept.clone() {
        Some(kept) => Claimed {
            step: match kept.step {
                Step::Bidding => Step::Claimed,
                step => step,
            },
            work: kept.work.granted(task),
            asked_at_once: task.asked_at_once(),
            ..kept
        },
        None => Claimed {
            asked_at_once: task.asked_at_once(),
            ..won(&task.space, Work::of(task))
        },
    };
    let step = granted.step;
    if kept.as_ref() != Some(&granted) {
        tx.put(&PoolClaimWriter::new(), granted);
    }
    step
}

pub(super) fn keep_queued(tx: &Write<'_>, space: &SpaceId) {
    if claimed(&tx.state(), space).is_none() {
        let claimed = Claimed {
            space: space.clone(),
            step: Step::Queued,
            work: Work::Job { memory: None },
            repository: None,
            blocker_revision: 0,
            displaces: false,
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

fn claimed(state: &State, space: &SpaceId) -> Option<Claimed> {
    state
        .get::<PoolClaimKind>(&Key::new(space.as_str()))
        .cloned()
}

pub(super) fn step_of(state: &State, space: &SpaceId) -> Option<Step> {
    claimed(state, space).map(|claimed| claimed.step)
}

pub(super) fn work_of(state: &State, space: &SpaceId) -> Option<Work> {
    claimed(state, space).map(|claimed| claimed.work)
}

/// Record this machine's claim of `space`, if it records one, as a won
/// hand-over's, whatever its bid's answer said so far.
pub(super) fn win_handover(tx: &Write<'_>, space: &SpaceId) {
    if let Some(kept) = claimed(&tx.state(), space) {
        let won = Claimed {
            step: Step::Claimed,
            work: Work::Handover,
            ..kept
        };
        tx.put(&PoolClaimWriter::new(), won);
    }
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

fn at_step(state: &State, step: Step) -> impl Iterator<Item = &Claimed> + '_ {
    (state.all::<PoolClaimKind>()).filter(move |claimed| claimed.step == step)
}

pub(crate) fn all(state: &State) -> Vec<Claimed> {
    state.all::<PoolClaimKind>().cloned().collect()
}

#[cfg(test)]
mod tests;
