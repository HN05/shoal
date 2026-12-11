//! What the hub records of each space that leaves a machine, handed over or
//! taken over: one operation of its operations kind of machines, whose
//! subject is the machine the space leaves and whose state says where the
//! space stands, until that machine retired its copy.
use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::packages::Destination;
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use super::decide::{Event, Standing, Step, decide};
use crate::follow_ups::FollowUps;
use crate::operations::{
    MachineOperation, MachineOperationKind, MachineOperationRecord, MachineOperations,
};

shoal_states::states! {
    /// Where a space that leaves a machine stands on the hub.
    HandoverState {
        /// The hub placed it on a machine, which it wrote back, and waits
        /// for its machine to release it.
        Placed => "placed",
        /// The hub keeps it for want of a machine that can launch its
        /// agent, which it wrote back, and waits for its machine to release
        /// it.
        Kept => "kept",
        /// Its machine released it. The hub continues it on the machine it
        /// placed it on, or else places it again as each machine reports its
        /// capacity.
        Released => "released",
        /// The hub asked the machine it chose to continue it, which has not
        /// claimed it.
        Continuing => "continuing",
        /// The machine the hub asked to continue it claimed it, which the
        /// machine it leaves may still be connected for, and imports it.
        /// Its answer that the import ended, or its report that lists the
        /// space as its own, moves it on; until one came, a lost answer has
        /// the hub ask that machine again.
        Importing => "importing",
        /// Another machine claimed it and has it, so the machine it left
        /// retires its copy.
        Claimed => "claimed",
    }
}

shoal_store::operation_lifecycle! {
    /// A space leaving a machine.
    pub(crate) HandoverStates(HandoverState) of MachineOperations
    where kind = MachineOperationKind::Handover {
        Placed => Released, Claimed;
        Kept => Released, Claimed;
        Released => Continuing, Claimed;
        Continuing => Importing, Claimed;
        Importing => Claimed;
    }
}

/// What the hub records of a space that leaves a machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Handover {
    pub space: SpaceId,
    /// The machine that continues it, once the hub chose one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<MemberId>,
}

impl Handover {
    /// A hand-over of `space` with nothing chosen yet, as a takeover starts
    /// one.
    pub fn of(space: &SpaceId) -> Self {
        Self {
            space: space.clone(),
            to: None,
        }
    }

    /// A hand-over of `space`, sent where `destination` says.
    pub fn placed(space: &SpaceId, destination: &Destination) -> Self {
        let to = match destination {
            Destination::Machine(decision) => Some(decision.machine.clone()),
            Destination::Hub => None,
        };
        Self {
            space: space.clone(),
            to,
        }
    }
}

/// The records the pins sample.
#[cfg(test)]
pub(crate) fn samples() -> Vec<Handover> {
    let space = |id: &str| SpaceId::from(id.to_owned());
    vec![
        Handover::of(&space("plan")),
        Handover {
            space: space("talk"),
            to: Some(MemberId::from("desk".to_owned())),
        },
    ]
}

/// Record that `to` took the space `space` over from `from`, which has yet
/// to retire its copy.
#[cfg(test)]
pub(crate) fn record_claimed(tx: &Write<'_>, (from, space): (&MemberId, &SpaceId), to: &MemberId) {
    let claimed = Standing {
        state: HandoverState::Claimed,
        handover: Handover {
            to: Some(to.clone()),
            ..Handover::of(space)
        },
    };
    let _ = apply(tx, (from, space), None, &Step::Record(claimed)).unwrap();
}

/// A hand-over as its operation's row holds it.
#[derive(Debug, Clone)]
pub(crate) struct Recorded {
    pub id: OperationId,
    /// The machine the space leaves.
    pub from: MemberId,
    pub standing: Standing,
    /// Whether a claim of this daemon run carries out its current step.
    pub claimed: bool,
}

fn read(operation: &MachineOperationRecord) -> Result<Recorded> {
    let state = operation.state()?;
    let MachineOperation::Handover(handover) = &operation.record else {
        anyhow::bail!("operation {} records no hand-over", operation.id);
    };
    Ok(Recorded {
        id: operation.id,
        from: operation.subject.clone(),
        standing: Standing {
            state,
            handover: handover.clone(),
        },
        claimed: operation.claimed(),
    })
}

/// Every space leaving a machine.
pub(crate) fn all(state: &State) -> Result<Vec<Recorded>> {
    let kind = MachineOperationKind::Handover;
    (operation_kinds::of_kind::<MachineOperations>(state, kind).into_iter())
        .map(read)
        .collect()
}

/// The spaces leaving the machine `from`.
pub(crate) fn of_member(state: &State, from: &MemberId) -> Result<Vec<Recorded>> {
    let operations = operation_kinds::of_subject::<MachineOperations>(state, from).into_iter();
    (operations.filter(|operation| operation.kind == MachineOperationKind::Handover))
        .map(read)
        .collect()
}

/// The hand-over of the space `space` from the machine `from`.
pub(crate) fn of_space(
    state: &State,
    from: &MemberId,
    space: &SpaceId,
) -> Result<Option<Recorded>> {
    let mut found = (of_member(state, from)?.into_iter())
        .filter(|recorded| &recorded.standing.handover.space == space);
    let recorded = found.next();
    ensure!(
        found.next().is_none(),
        "the hub records more than one hand-over of space {space} from machine {from}"
    );
    Ok(recorded)
}

/// The hand-overs of the space `space`, whichever machines it leaves.
pub(crate) fn of_space_from_any(state: &State, space: &SpaceId) -> Result<Vec<Recorded>> {
    let handovers = all(state)?.into_iter();
    Ok(handovers
        .filter(|recorded| &recorded.standing.handover.space == space)
        .collect())
}

/// Decide what `event` does to the hand-over of `space` from `from`,
/// record it, and return it with what follows.
pub(crate) fn change(
    tx: &Write<'_>,
    (from, space): (&MemberId, &SpaceId),
    event: Event,
) -> Result<(Step, FollowUps)> {
    let recorded = of_space(&tx.state(), from, space)?;
    let current = (recorded.as_ref()).map(|recorded| (recorded.id, &recorded.standing));
    let step = decide(space, current, event)?;
    let follow_ups = apply(tx, (from, space), recorded.as_ref(), &step)?;
    Ok((step, follow_ups))
}

/// Record that the hub places the space `space`, which `from` hands over,
/// as `handover` says, and return the ID of the hand-over that placement
/// records, which the machine's release names, with what follows.
pub(crate) fn place(
    tx: &Write<'_>,
    (from, space): (&MemberId, &SpaceId),
    handover: Handover,
) -> Result<(OperationId, FollowUps)> {
    let (_, follow_ups) = change(tx, (from, space), Event::Placed { handover })?;
    let placed = of_space(&tx.state(), from, space)?;
    let placed = placed.with_context(|| format!("no placement of space {space} is recorded"))?;
    Ok((placed.id, follow_ups))
}

/// Record `step` of the hand-over of `space` from `from`, which stood as
/// `recorded`. A step that changed it wakes the work that waits on the
/// hand-overs.
pub(crate) fn apply(
    tx: &Write<'_>,
    (from, space): (&MemberId, &SpaceId),
    recorded: Option<&Recorded>,
    step: &Step,
) -> Result<FollowUps> {
    match (step, recorded) {
        (Step::Unchanged, _) | (Step::Finish, None) => return Ok(FollowUps::default()),
        _ => {}
    }
    record_step(tx, (from, space), recorded, step)?;
    Ok(FollowUps::handovers())
}

/// Record `step`, which changes the hand-over of `space` from `from`,
/// which stood as `recorded`.
fn record_step(
    tx: &Write<'_>,
    (from, space): (&MemberId, &SpaceId),
    recorded: Option<&Recorded>,
    step: &Step,
) -> Result<()> {
    match (step, recorded) {
        (Step::Unchanged, _) | (Step::Finish, None) => Ok(()),
        (Step::Finish, Some(recorded)) => {
            MachineOperations::finish(tx, recorded.id);
            Ok(())
        }
        (Step::Record(after) | Step::Replace(after), None) => start(tx, from, after),
        (Step::Replace(after), Some(recorded)) => {
            MachineOperations::finish(tx, recorded.id);
            start(tx, from, after)
        }
        (Step::Record(after), Some(recorded)) if after.state == recorded.standing.state => {
            rewrite(tx, recorded.id, after)
        }
        (Step::Record(after), Some(recorded)) => {
            let before = recorded.standing.state;
            let moved = HandoverStates::transition(tx, &recorded.id, &[before], after.state)?;
            ensure!(
                moved == Transition::Moved,
                "the hand-over of space {space} changed while its decision was recorded"
            );
            rewrite(tx, recorded.id, after)
        }
    }
}

fn start(tx: &Write<'_>, from: &MemberId, standing: &Standing) -> Result<()> {
    let record = MachineOperation::Handover(standing.handover.clone());
    let kind = MachineOperationKind::Handover;
    MachineOperations::start(tx, from, kind, standing.state, record);
    Ok(())
}

fn rewrite(tx: &Write<'_>, id: OperationId, standing: &Standing) -> Result<()> {
    let record = MachineOperation::Handover(standing.handover.clone());
    MachineOperations::rewrite(tx, id, record)
}

/// Record that `claim`, a claim of this daemon run, carries out the step
/// the hand-over `id` stands at.
pub(crate) fn claim(tx: &Write<'_>, id: OperationId, claim: ClaimId) -> Result<()> {
    MachineOperations::claim(tx, id, claim.into())
}

#[cfg(test)]
mod tests;
