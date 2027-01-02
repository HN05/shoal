use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::packages::{Departure, Destination};
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use super::decide::{self, Event, Standing, Step, decide};
use crate::follow_ups::FollowUps;
use crate::operations::{
    MachineOperation, MachineOperationKind, MachineOperationRecord, MachineOperations,
};

shoal_states::states! {
    HandoverState {
        Placed => "placed",
        Kept => "kept",
        Released => "released",
        Continuing => "continuing",
        /// Until the import's answer or a report that lists the space came, a
        /// lost answer has
        /// the hub ask that machine again.
        Importing => "importing",
        Claimed => "claimed",
    }
}

shoal_store::operation_lifecycle! {
    pub(crate) HandoverStates(HandoverState) of MachineOperations
    where kind = MachineOperationKind::Handover {
        Placed => Released, Claimed;
        Kept => Released, Claimed;
        Released => Continuing, Claimed;
        Continuing => Released, Importing, Claimed;
        Importing => Claimed;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Handover {
    pub space: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<MemberId>,
    /// Whether the hub took it over while its machine stayed dark, rather
    /// than its machine handing it over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dark: bool,
}

impl Handover {
    pub fn of(space: &SpaceId) -> Self {
        Self {
            space: space.clone(),
            to: None,
            dark: false,
        }
    }

    /// A takeover of `space` from its dark machine, which waits in the
    /// hub's pool for a machine to win it.
    pub fn taken_over(space: &SpaceId) -> Self {
        Self {
            dark: true,
            ..Self::of(space)
        }
    }

    pub fn departure(&self) -> Departure {
        match self.dark {
            true => Departure::WentDark,
            false => Departure::HandedOver,
        }
    }

    pub fn placed(space: &SpaceId, destination: &Destination) -> Self {
        let to = match destination {
            Destination::Machine(decision) => Some(decision.machine.clone()),
            Destination::Hub => None,
        };
        Self {
            to,
            ..Self::of(space)
        }
    }
}

#[cfg(test)]
pub(crate) fn samples() -> Vec<Handover> {
    let space = |id: &str| SpaceId::from(id.to_owned());
    vec![
        Handover::of(&space("plan")),
        Handover {
            space: space("talk"),
            to: Some(MemberId::from("desk".to_owned())),
            dark: false,
        },
        Handover::taken_over(&space("lent")),
    ]
}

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

#[derive(Debug, Clone)]
pub(crate) struct Recorded {
    pub id: OperationId,
    pub from: MemberId,
    pub standing: Standing,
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

pub(crate) fn all(state: &State) -> Result<Vec<Recorded>> {
    let kind = MachineOperationKind::Handover;
    (operation_kinds::of_kind::<MachineOperations>(state, kind).into_iter())
        .map(read)
        .collect()
}

pub(crate) fn of_member(state: &State, from: &MemberId) -> Result<Vec<Recorded>> {
    let operations = operation_kinds::of_subject::<MachineOperations>(state, from).into_iter();
    (operations.filter(|operation| operation.kind == MachineOperationKind::Handover))
        .map(read)
        .collect()
}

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

pub(crate) fn of_space_from_any(state: &State, space: &SpaceId) -> Result<Vec<Recorded>> {
    let handovers = all(state)?.into_iter();
    Ok(handovers
        .filter(|recorded| &recorded.standing.handover.space == space)
        .collect())
}

pub(crate) fn change(
    tx: &Write<'_>,
    (from, space): (&MemberId, &SpaceId),
    event: Event,
) -> Result<(Step, FollowUps)> {
    let recorded = of_space(&tx.state(), from, space)?;
    let current = (recorded.as_ref()).map(|recorded| (recorded.id, &recorded.standing));
    let refused = matches!(event, Event::Refused);
    let step = decide(space, current, event)?;
    let follow_ups = apply(tx, (from, space), recorded.as_ref(), &step)?;
    let winner = recorded.and_then(|recorded| recorded.standing.handover.to);
    if refused
        && step != Step::Unchanged
        && let Some(winner) = winner
    {
        crate::pool::offer_handover_again(tx, space, &winner);
        return Ok((step, follow_ups.and(FollowUps::pool())));
    }
    Ok((step, follow_ups))
}

pub(crate) fn continue_won(
    tx: &Write<'_>,
    (from, space): (&MemberId, &SpaceId),
    to: &MemberId,
) -> Result<(bool, FollowUps)> {
    let continuing = Event::Continue { to: to.clone() };
    let (_, mut follow_ups) = change(tx, (from, space), continuing)?;
    let recorded = of_space(&tx.state(), from, space)?;
    let continues =
        (recorded.as_ref()).is_some_and(|recorded| decide::continues_on(&recorded.standing, to));
    if !continues && crate::pool::drop_handover(tx, space) {
        follow_ups = follow_ups.and(FollowUps::pool());
    }
    Ok((continues, follow_ups))
}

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
    let pooled = !decide::pools(step) && crate::pool::drop_handover(tx, space);
    Ok(match pooled {
        true => FollowUps::handovers().and(FollowUps::pool()),
        false => FollowUps::handovers(),
    })
}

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

pub(crate) fn claim(tx: &Write<'_>, id: OperationId, claim: ClaimId) -> Result<()> {
    MachineOperations::claim(tx, id, claim.into())
}

#[cfg(test)]
mod tests;
