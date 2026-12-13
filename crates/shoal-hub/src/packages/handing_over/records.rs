//! Each hand-over state is recorded before the step that reaches the hub.
use std::collections::HashSet;

use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use super::decide::{Event, Step, decide};
use crate::operations::{
    MemberOperation, MemberOperationKind, MemberOperationRecord, MemberOperations,
};
use crate::time::UnixTime;

shoal_states::states! {
    HandingState {
        Packaging => "packaging",
        Placing => "placing",
        /// Once its link opens again, it asks the hub where the space
        /// went.
        Unconfirmed => "unconfirmed",
        Released => "released",
        Stayed => "stayed",
    }
}

shoal_store::operation_lifecycle! {
    pub(crate) HandingStates(HandingState) of MemberOperations
    where kind = MemberOperationKind::Handover {
        Packaging => Placing, Unconfirmed, Stayed;
        Placing => Packaging, Unconfirmed, Stayed;
        Unconfirmed => Released, Stayed;
        Stayed => Packaging;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct HandingOver {
    pub began_at: UnixTime,
}

#[cfg(test)]
pub(crate) fn samples() -> Vec<HandingOver> {
    vec![HandingOver {
        began_at: UnixTime::from_seconds(1_700_000_000),
    }]
}

struct Recorded {
    id: OperationId,
    state: HandingState,
    claimed: bool,
}

fn read(operation: &MemberOperationRecord) -> Result<Recorded> {
    Ok(Recorded {
        id: operation.id,
        state: operation.state()?,
        claimed: operation.claimed(),
    })
}

fn all(state: &State) -> Result<Vec<(SpaceId, Recorded)>> {
    let kind = MemberOperationKind::Handover;
    (operation_kinds::of_kind::<MemberOperations>(state, kind).into_iter())
        .map(|operation| Ok((operation.subject.clone(), read(operation)?)))
        .collect()
}

fn of_space(state: &State, id: &SpaceId) -> Result<Option<Recorded>> {
    let operations = operation_kinds::of_subject::<MemberOperations>(state, id).into_iter();
    let mut handing =
        operations.filter(|operation| operation.kind == MemberOperationKind::Handover);
    let recorded = handing.next().map(read).transpose()?;
    ensure!(
        handing.next().is_none(),
        "space {id} has more than one record of handing it over"
    );
    Ok(recorded)
}

pub(crate) fn state(state: &State, id: &SpaceId) -> Result<Option<HandingState>> {
    Ok(of_space(state, id)?.map(|recorded| recorded.state))
}

pub(crate) fn spaces(
    state: &State,
    which: impl Fn(HandingState) -> bool,
) -> Result<HashSet<SpaceId>> {
    Ok((all(state)?.into_iter())
        .filter(|(_, recorded)| which(recorded.state))
        .map(|(id, _)| id)
        .collect())
}

/// None of these still forgets its restores, so the hub's answer about them may bring them back.
pub(crate) fn unconfirmed(state: &State) -> Result<Vec<SpaceId>> {
    Ok((all(state)?.into_iter())
        .filter(|(_, recorded)| recorded.state == HandingState::Unconfirmed && !recorded.claimed)
        .map(|(id, _)| id)
        .collect())
}

pub(crate) fn claim(tx: &Write<'_>, id: &SpaceId, claim: ClaimId) -> Result<()> {
    let recorded = of_space(&tx.state(), id)?;
    let Some(recorded) = recorded else {
        anyhow::bail!("no hand-over of space {id} is recorded");
    };
    MemberOperations::claim(tx, recorded.id, claim.into())
}

pub(crate) fn change(tx: &Write<'_>, id: &SpaceId, event: Event) -> Result<Step> {
    let recorded = of_space(&tx.state(), id)?;
    let step = decide(recorded.as_ref().map(|recorded| recorded.state), event);
    match (step, recorded) {
        (Step::Unchanged, _) | (Step::Finish, None) => {}
        (Step::Finish, Some(recorded)) => {
            MemberOperations::finish(tx, recorded.id);
        }
        (Step::Record(state), None) => {
            let began_at = began_at(event).unwrap_or_else(UnixTime::now);
            let record = MemberOperation::Handover(HandingOver { began_at });
            let kind = MemberOperationKind::Handover;
            MemberOperations::start(tx, id, kind, state, record);
        }
        (Step::Record(state), Some(recorded)) => {
            if state != recorded.state {
                let moved = HandingStates::transition(tx, &recorded.id, &[recorded.state], state)?;
                ensure!(
                    moved == Transition::Moved,
                    "the hand-over of space {id} changed while its decision was recorded"
                );
            }
            if let Some(began_at) = began_at(event) {
                let record = MemberOperation::Handover(HandingOver { began_at });
                MemberOperations::rewrite(tx, recorded.id, record)?;
            }
        }
    }
    Ok(step)
}

fn began_at(event: Event) -> Option<UnixTime> {
    match event {
        Event::Begin { at } => Some(at),
        _ => None,
    }
}

pub(crate) fn change_each(
    tx: &Write<'_>,
    which: impl Fn(HandingState) -> bool,
    event: Event,
) -> Result<Vec<SpaceId>> {
    let mut changed = Vec::new();
    for (id, recorded) in all(&tx.state())? {
        if which(recorded.state) {
            change(tx, &id, event)?;
            changed.push(id);
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests;
