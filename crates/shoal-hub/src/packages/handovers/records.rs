//! What the hub records of each space that leaves a machine, handed over or
//! taken over: one operation of its operations table of machines, whose
//! subject is the machine the space leaves and whose state says where the
//! space stands, until that machine retired its copy.
use anyhow::{Result, ensure};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::packages::Destination;
use shoal_store::Write;
use shoal_store::operations::{self, Operation, OperationId};
use shoal_store::transitions::Transition;

use super::decide::{Event, Standing, Step, decide, follow};
use crate::follow_ups::FollowUps;
use crate::kept_messages::{self, Kept as KeptMessage};
use crate::operations::{MachineOperation, MachineOperationKind, MachineOperations};
use shoal_store::records::Json;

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
        /// capacity. A chat waits here until the workspace whose worktree it
        /// runs in is claimed, and goes where that workspace went.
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

shoal_store::lifecycle! {
    /// A space leaving a machine.
    pub(crate) HandoverStates(HandoverState) in hub_machine_operations.state by id: OperationId
    where kind = MachineOperationKind::Handover {
        Placed => Released, Claimed;
        Kept => Released, Claimed;
        Released => Continuing, Claimed;
        Continuing => Importing, Claimed;
        Importing => Claimed;
    }
    schema = crate::SCHEMA;
}

/// What the hub records of a space that leaves a machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Handover {
    pub space: SpaceId,
    /// The machine that continues it, once the hub chose one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<MemberId>,
    /// The workspace whose worktree the space, a chat, runs in, which it
    /// follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<SpaceId>,
    /// Where the hub wrote back that it sends the space, as the link
    /// carried it, which the chats in its worktree go to too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<KeptMessage>,
}

impl Handover {
    /// A hand-over of `space` with nothing chosen yet, as a takeover starts
    /// one.
    pub fn of(space: &SpaceId) -> Self {
        Self {
            space: space.clone(),
            to: None,
            within: None,
            destination: None,
        }
    }

    /// A hand-over of `space`, a chat in the worktree of `within` or not,
    /// sent where `destination` says.
    pub fn placed(
        space: &SpaceId,
        within: Option<&SpaceId>,
        destination: &Destination,
    ) -> Result<Self> {
        let to = match destination {
            Destination::Machine(decision) => Some(decision.machine.clone()),
            Destination::Hub => None,
        };
        Ok(Self {
            space: space.clone(),
            to,
            within: within.cloned(),
            destination: Some(kept_messages::column(destination)?.into_inner()),
        })
    }

    /// Where the hub wrote back that it sends the space.
    pub fn destination(&self) -> Result<Option<Destination>> {
        (self.destination.clone())
            .map(|destination| kept_messages::read(Json::new(destination)))
            .transpose()
    }
}

/// The records the pins sample.
#[cfg(test)]
pub(crate) fn samples() -> Vec<Handover> {
    let space = |id: &str| SpaceId::from(id.to_owned());
    let destination = |release| {
        let hub = serde_json::json!({"to": "hub"});
        Some(kept_messages::of_release(release, &hub).into_inner())
    };
    vec![
        Handover::of(&space("plan")),
        Handover {
            space: space("talk"),
            to: Some(MemberId::from("desk".to_owned())),
            within: Some(space("fix")),
            destination: destination(Some("0.22.1")),
        },
        // As a release before Shoal recorded releases kept it.
        Handover {
            destination: destination(None),
            ..Handover::of(&space("fix"))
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

fn read(operation: Operation<MachineOperations>) -> Result<Recorded> {
    let state = operation.state()?;
    let MachineOperation::Handover(handover) = operation.record else {
        anyhow::bail!("operation {} records no hand-over", operation.id);
    };
    Ok(Recorded {
        id: operation.id,
        from: operation.subject,
        standing: Standing { state, handover },
        claimed: operation.claimed,
    })
}

/// Every space leaving a machine.
pub(crate) fn all(tx: &Connection) -> Result<Vec<Recorded>> {
    let kind = MachineOperationKind::Handover;
    (operations::of_kind::<MachineOperations>(tx, kind)?.into_iter())
        .map(read)
        .collect()
}

/// The spaces leaving the machine `from`.
pub(crate) fn of_member(tx: &Connection, from: &MemberId) -> Result<Vec<Recorded>> {
    let operations = operations::of_subject::<MachineOperations>(tx, from)?.into_iter();
    (operations.filter(|operation| operation.kind == MachineOperationKind::Handover))
        .map(read)
        .collect()
}

/// The hand-over of the space `space` from the machine `from`.
pub(crate) fn of_space(
    tx: &Connection,
    from: &MemberId,
    space: &SpaceId,
) -> Result<Option<Recorded>> {
    let mut found = (of_member(tx, from)?.into_iter())
        .filter(|recorded| &recorded.standing.handover.space == space);
    let recorded = found.next();
    ensure!(
        found.next().is_none(),
        "the hub records more than one hand-over of space {space} from machine {from}"
    );
    Ok(recorded)
}

/// Decide what `event` does to the hand-over of `space` from `from`,
/// record it, and return it with what follows.
pub(crate) fn change(
    tx: &Write<'_>,
    (from, space): (&MemberId, &SpaceId),
    event: Event,
) -> Result<(Step, FollowUps)> {
    let recorded = of_space(tx, from, space)?;
    let step = decide(
        space,
        recorded.as_ref().map(|recorded| &recorded.standing),
        event,
    )?;
    let follow_ups = apply(tx, (from, space), recorded.as_ref(), &step)?;
    Ok((step, follow_ups))
}

/// Record `step` of the hand-over of `space` from `from`, which stood as
/// `recorded`, and what it does to the chats in its worktree that follow
/// it from the same machine, in the same write.
pub(crate) fn apply(
    tx: &Write<'_>,
    (from, space): (&MemberId, &SpaceId),
    recorded: Option<&Recorded>,
    step: &Step,
) -> Result<FollowUps> {
    let mut follow_ups = write_step(tx, (from, space), recorded, step)?;
    let workspace = match step {
        Step::Unchanged => return Ok(follow_ups),
        Step::Record(after) | Step::Replace(after) => Some(after),
        Step::Finish => None,
    };
    let Some(event) = follow(workspace) else {
        return Ok(follow_ups);
    };
    for chat in of_member(tx, from)? {
        let handover = &chat.standing.handover;
        if handover.within.as_ref() == Some(space) {
            let (_, followed) = change(tx, (from, &handover.space.clone()), event.clone())?;
            follow_ups = follow_ups.and(followed);
        }
    }
    Ok(follow_ups)
}

/// Have the chat `chat`, which `from` released, follow the workspace whose
/// worktree it runs in, as that workspace's hand-over stands now: a chat
/// released after its workspace went or stayed goes or stays at once.
pub(crate) fn follow_workspace(
    tx: &Write<'_>,
    from: &MemberId,
    chat: &SpaceId,
) -> Result<FollowUps> {
    let within = of_space(tx, from, chat)?.and_then(|chat| chat.standing.handover.within);
    let Some(workspace) = within else {
        return Ok(FollowUps::default());
    };
    let workspace = of_space(tx, from, &workspace)?;
    match follow(workspace.as_ref().map(|workspace| &workspace.standing)) {
        Some(event) => Ok(change(tx, (from, chat), event)?.1),
        None => Ok(FollowUps::default()),
    }
}

/// Record `step` of the hand-over of `space` from `from`, which stood as
/// `recorded`. A step that changed it wakes the work that waits on the
/// hand-overs.
fn write_step(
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
        (Step::Finish, Some(recorded)) => operations::finish::<MachineOperations>(tx, recorded.id),
        (Step::Record(after) | Step::Replace(after), None) => start(tx, from, after),
        (Step::Replace(after), Some(recorded)) => {
            operations::finish::<MachineOperations>(tx, recorded.id)?;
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
    operations::start::<MachineOperations>(tx, from, kind, &standing.state, record).map(drop)
}

fn rewrite(tx: &Write<'_>, id: OperationId, standing: &Standing) -> Result<()> {
    let record = MachineOperation::Handover(standing.handover.clone());
    operations::rewrite::<MachineOperations>(tx, id, record)
}

/// Record that `claim`, a claim of this daemon run, carries out the step
/// the hand-over `id` stands at.
pub(crate) fn claim(tx: &Write<'_>, id: OperationId, claim: ClaimId) -> Result<()> {
    operations::claim::<MachineOperations>(tx, id, &claim)
}

#[cfg(test)]
mod tests;
