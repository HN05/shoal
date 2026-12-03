//! What a machine records of handing each of its spaces over: one
//! operation of its operations table per space, whose state says where the
//! hand-over stands, recorded before each step that reaches the hub.
use std::collections::HashSet;

use anyhow::{Result, ensure};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::operations::{self, Operation, OperationId};
use shoal_store::transitions::Transition;

use super::decide::{Event, Step, decide};
use crate::operations::{MemberOperation, MemberOperationKind, MemberOperations};
use crate::time::UnixTime;

shoal_states::states! {
    /// Where handing one of this machine's spaces over stands.
    HandingState {
        /// Its final package is on its way to the hub, recorded before its
        /// stream starts.
        Packaging => "packaging",
        /// Its final package reached the hub, which places the space.
        Placing => "placing",
        /// This machine told the hub it leaves the space where the hub sends
        /// it, recorded before the word went, and the hub has not confirmed
        /// it. Once its link opens again, it asks the hub where the space
        /// went.
        Unconfirmed => "unconfirmed",
        /// The hub confirmed the release, so the space continues elsewhere
        /// and this machine retires its copy once the hub names it.
        Released => "released",
        /// The space stays here, and a later hand-over tries it again.
        Stayed => "stayed",
    }
}

shoal_store::lifecycle! {
    /// Handing one of this machine's spaces over.
    pub(crate) HandingStates(HandingState) in hub_member_operations.state by id: OperationId
    where kind = MemberOperationKind::Handover {
        Packaging => Placing, Unconfirmed, Stayed;
        Placing => Packaging, Unconfirmed, Stayed;
        Unconfirmed => Released, Stayed;
        Stayed => Packaging;
    }
    schema = crate::SCHEMA;
}

/// What a machine records of handing one of its spaces over beside its
/// state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct HandingOver {
    /// When the hand-over that stands now began.
    pub began_at: UnixTime,
}

/// The records the pins sample.
#[cfg(test)]
pub(crate) fn samples() -> Vec<HandingOver> {
    vec![HandingOver {
        began_at: UnixTime::from_seconds(1_700_000_000),
    }]
}

/// A space's hand-over, as its operation's row holds it.
struct Recorded {
    id: OperationId,
    state: HandingState,
    /// Whether a claim of this daemon run carries out its current step.
    claimed: bool,
}

fn read(operation: Operation<MemberOperations>) -> Result<Recorded> {
    Ok(Recorded {
        id: operation.id,
        state: operation.state()?,
        claimed: operation.claimed,
    })
}

/// The hand-overs of this machine's spaces, each with its space.
fn all(tx: &Connection) -> Result<Vec<(SpaceId, Recorded)>> {
    let kind = MemberOperationKind::Handover;
    (operations::of_kind::<MemberOperations>(tx, kind)?.into_iter())
        .map(|operation| Ok((operation.subject.clone(), read(operation)?)))
        .collect()
}

/// The hand-over of the space `id`, none while none runs.
fn of_space(tx: &Connection, id: &SpaceId) -> Result<Option<Recorded>> {
    let operations = operations::of_subject::<MemberOperations>(tx, id)?.into_iter();
    let mut handing =
        operations.filter(|operation| operation.kind == MemberOperationKind::Handover);
    let recorded = handing.next().map(read).transpose()?;
    ensure!(
        handing.next().is_none(),
        "space {id} has more than one record of handing it over"
    );
    Ok(recorded)
}

/// The state the hand-over of the space `id` stands in, none while none
/// runs.
#[cfg(test)]
pub(crate) fn state(tx: &Connection, id: &SpaceId) -> Result<Option<HandingState>> {
    Ok(of_space(tx, id)?.map(|recorded| recorded.state))
}

/// The spaces whose hand-over stands in a state `which` takes.
pub(crate) fn spaces(
    tx: &Connection,
    which: impl Fn(HandingState) -> bool,
) -> Result<HashSet<SpaceId>> {
    Ok((all(tx)?.into_iter())
        .filter(|(_, recorded)| which(recorded.state))
        .map(|(id, _)| id)
        .collect())
}

/// The spaces whose release this machine recorded as unconfirmed while no
/// claim of this daemon run carries the hand-over on: none still forgets
/// its restores, so the hub's answer about them may bring them back.
pub(crate) fn unconfirmed(tx: &Connection) -> Result<Vec<SpaceId>> {
    Ok((all(tx)?.into_iter())
        .filter(|(_, recorded)| recorded.state == HandingState::Unconfirmed && !recorded.claimed)
        .map(|(id, _)| id)
        .collect())
}

/// Record that `claim`, a claim of this daemon run, carries out the step
/// the hand-over of the space `id` stands at.
pub(crate) fn claim(tx: &Write<'_>, id: &SpaceId, claim: ClaimId) -> Result<()> {
    let recorded = of_space(tx, id)?;
    let Some(recorded) = recorded else {
        anyhow::bail!("no hand-over of space {id} is recorded");
    };
    operations::claim::<MemberOperations>(tx, recorded.id, &claim)
}

/// Decide what `event` does to the hand-over of the space `id`, record it,
/// and return it.
pub(crate) fn change(tx: &Write<'_>, id: &SpaceId, event: Event) -> Result<Step> {
    let recorded = of_space(tx, id)?;
    let step = decide(recorded.as_ref().map(|recorded| recorded.state), event);
    match (step, recorded) {
        (Step::Unchanged, _) | (Step::Finish, None) => {}
        (Step::Finish, Some(recorded)) => {
            operations::finish::<MemberOperations>(tx, recorded.id)?;
        }
        (Step::Record(state), None) => {
            let began_at = began_at(event).unwrap_or_else(UnixTime::now);
            let record = MemberOperation::Handover(HandingOver { began_at });
            let kind = MemberOperationKind::Handover;
            operations::start::<MemberOperations>(tx, id, kind, &state, record)?;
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
                operations::rewrite::<MemberOperations>(tx, recorded.id, record)?;
            }
        }
    }
    Ok(step)
}

/// When the hand-over `event` begins began.
fn began_at(event: Event) -> Option<UnixTime> {
    match event {
        Event::Begin { at } => Some(at),
        _ => None,
    }
}

/// Decide what `event` does to the hand-over of each space `which` takes,
/// record it, and return those spaces.
pub(crate) fn change_each(
    tx: &Write<'_>,
    which: impl Fn(HandingState) -> bool,
    event: Event,
) -> Result<Vec<SpaceId>> {
    let mut changed = Vec::new();
    for (id, recorded) in all(tx)? {
        if which(recorded.state) {
            change(tx, &id, event)?;
            changed.push(id);
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests;
