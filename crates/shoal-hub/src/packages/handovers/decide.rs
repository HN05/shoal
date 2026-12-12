//! The decisions that move a space's hand-over on the hub: each a pure
//! function of the hand-over as the store records it and an event, which
//! returns its next state, or that it ends.
use anyhow::{Result, bail};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::operations::OperationId;

use super::records::{Handover, HandoverState};

/// A hand-over as its operation records it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Standing {
    pub state: HandoverState,
    pub handover: Handover,
}

/// What happens to a space's hand-over.
#[derive(Debug, Clone)]
pub(crate) enum Event {
    /// The hub took the space's final package and places it as `handover`
    /// says, on a machine or kept for want of one, as it writes back to
    /// the machine it leaves.
    Placed { handover: Handover },
    /// The hub takes it over from its machine, which stayed dark, through
    /// its pool: it waits there, released to no machine, until one wins it.
    TakenOver,
    /// That machine never read where the hub places it.
    Unanswered,
    /// Its machine leaves it to the hub, as the placement of the hand-over
    /// `handover` told it.
    Released { handover: OperationId },
    /// Its machine is back: its link opened, it stays after all, or it asks
    /// whether a release the hub never confirmed went. It keeps each space
    /// the hub chose no machine for.
    Back,
    /// The hub asks `to` to continue it: the machine it placed it on, or
    /// the first that placement chose for a space it kept.
    Continue { to: MemberId },
    /// The call that asked the chosen machine to continue it ended, with
    /// its answer that the space continues there, or without one.
    Continued { answered: bool },
    /// The machine `on` reported the space as its own, which ends the
    /// import its claim began there.
    Arrived { on: MemberId },
    /// The machine it left retired its copy.
    Retired,
    /// The hub revoked the machine it left.
    Revoked,
}

/// What a hand-over does on an event.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Step {
    /// It goes on as it was.
    Unchanged,
    /// It goes on as this says.
    Record(Standing),
    /// It starts again as this says, in place of one its machine did not
    /// release.
    Replace(Standing),
    /// It ends, and the space stays where the directory lists it.
    Finish,
}

/// What `event` does to the hand-over of the space `space` from a machine,
/// `recorded` as its operation's ID and where it stands, none before one
/// started. Refuses a placement the hand-over does not allow, and a release
/// of any placement but the one it waits on.
pub(crate) fn decide(
    space: &SpaceId,
    recorded: Option<(OperationId, &Standing)>,
    event: Event,
) -> Result<Step> {
    use HandoverState::{Claimed, Continuing, Importing, Kept, Placed, Released};
    let id = recorded.map(|(id, _)| id);
    let standing = recorded.map(|(_, standing)| standing);
    let state = standing.map(|standing| standing.state);
    let to = standing.and_then(|standing| standing.handover.to.as_ref());
    Ok(match event {
        Event::Placed { handover } => {
            let placed = Standing {
                state: match handover.to {
                    Some(_) => Placed,
                    None => Kept,
                },
                handover,
            };
            match state {
                None => Step::Record(placed),
                Some(Placed | Kept) => Step::Replace(placed),
                Some(Released | Continuing | Importing) => {
                    bail!("space {space} is handed over already")
                }
                Some(Claimed) => bail!("another machine took space {space} over from this machine"),
            }
        }
        Event::TakenOver => {
            let pooled = Standing {
                state: Released,
                handover: Handover::taken_over(space),
            };
            match state {
                None => Step::Record(pooled),
                // A placement its machine never released holds nothing back.
                Some(Placed | Kept) => Step::Replace(pooled),
                Some(Released | Continuing | Importing) => {
                    bail!("space {space} is handed over already")
                }
                Some(Claimed) => bail!("another machine took space {space} over from this machine"),
            }
        }
        Event::Unanswered | Event::Back => match state {
            Some(Placed | Kept) => Step::Finish,
            Some(Released) if to.is_none() => Step::Finish,
            _ => Step::Unchanged,
        },
        Event::Released { handover } => match state {
            Some(Placed | Kept) if id == Some(handover) => {
                Step::Record(moved(space, standing, Released, to))
            }
            Some(Placed | Kept) => {
                bail!(
                    "the release of space {space} names another hand-over than the one that waits"
                )
            }
            _ => bail!("no hand-over of space {space} waits for its machine's word"),
        },
        Event::Continue { to: chosen } => match state {
            Some(Released) => Step::Record(moved(space, standing, Continuing, Some(&chosen))),
            _ => Step::Unchanged,
        },
        // A machine answers once its import ended, which its claim began,
        // so an answer moves the space there. One that claimed it without
        // answering is asked again; one that did not claim it has it not.
        Event::Continued { answered } => match (state, answered) {
            (Some(Continuing | Importing), true) => {
                Step::Record(moved(space, standing, Claimed, to))
            }
            (Some(Continuing), false) => Step::Finish,
            _ => Step::Unchanged,
        },
        Event::Arrived { on } => match state {
            Some(Importing) if to == Some(&on) => Step::Record(moved(space, standing, Claimed, to)),
            _ => Step::Unchanged,
        },
        Event::Retired => match state {
            Some(Claimed) => Step::Finish,
            _ => Step::Unchanged,
        },
        Event::Revoked => match state {
            Some(_) => Step::Finish,
            None => Step::Unchanged,
        },
    })
}

/// The hand-over of `space`, `standing` or a new one, in `state`, which
/// `to` continues.
fn moved(
    space: &SpaceId,
    standing: Option<&Standing>,
    state: HandoverState,
    to: Option<&MemberId>,
) -> Standing {
    let handover =
        standing.map_or_else(|| Handover::of(space), |standing| standing.handover.clone());
    Standing {
        state,
        handover: Handover {
            to: to.cloned(),
            ..handover
        },
    }
}

/// Whether a space whose hand-over from its machine stands as `standing`,
/// none once it ended, is still that machine's own, which the hub chose no
/// other machine for. One without a hand-over is when the directory lists
/// it under that machine, `listed_here`.
pub(crate) fn unchosen(standing: Option<&Standing>, listed_here: bool) -> bool {
    use HandoverState::{Kept, Placed, Released};
    match standing {
        None => listed_here,
        Some(standing) => match standing.state {
            Placed | Kept => true,
            Released => standing.handover.to.is_none(),
            _ => false,
        },
    }
}

/// Whether the hub asked a machine to continue the space of the hand-over
/// `standing`, which that machine may have claimed.
pub(crate) fn continues(standing: &Standing) -> bool {
    use HandoverState::{Continuing, Importing};
    matches!(standing.state, Continuing | Importing)
}

/// Whether the hand-over `standing` continues its space on `to`.
pub(crate) fn continues_on(standing: &Standing, to: &MemberId) -> bool {
    continues(standing) && standing.handover.to.as_ref() == Some(to)
}

/// Whether the hand-over that `step` leaves may keep its space's task in
/// the hub's pool: one the hub carries on, as [`carried_on`] says.
pub(crate) fn pools(step: &Step) -> bool {
    match step {
        Step::Unchanged => true,
        Step::Record(standing) | Step::Replace(standing) => carried_on(standing),
        Step::Finish => false,
    }
}

/// Whether a background task carries the hand-over `standing` on: one
/// released, or one whose continuation a call carries.
pub(crate) fn carried_on(standing: &Standing) -> bool {
    matches!(
        standing.state,
        HandoverState::Released | HandoverState::Continuing | HandoverState::Importing
    )
}

/// Why a claim does not take a space over.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ClaimRefused {
    /// The hub hands the space over to this other machine.
    HandedTo(MemberId),
    /// The machine it would leave is connected and did not hand it over.
    Connected,
}

/// What `claimer`'s claim of `space` does to `standing`, the hand-over of
/// that space from the machine the directory lists it under, none before
/// one started: it takes the space over from the hub's package. Refused
/// while the hub hands the space, released, to another machine, and while
/// the machine it leaves is `connected`, as the store records its link,
/// unless that machine handed it to `claimer`. A placement its machine
/// never released blocks no takeover once that machine is away.
pub(crate) fn decide_claim(
    space: &SpaceId,
    standing: Option<&Standing>,
    claimer: &MemberId,
    connected: bool,
) -> Result<Step, ClaimRefused> {
    use HandoverState::{Claimed, Continuing, Importing};
    if let Some(to) = standing.and_then(|standing| handed_elsewhere(standing, claimer)) {
        return Err(ClaimRefused::HandedTo(to.clone()));
    }
    let state = standing.map(|standing| standing.state);
    let to = standing.and_then(|standing| standing.handover.to.as_ref());
    match (state, to) {
        // The claim of the machine the hub asked to continue it, which then
        // imports it.
        (Some(Continuing), Some(to)) if to == claimer => {
            return Ok(Step::Record(moved(
                space,
                standing,
                Importing,
                Some(claimer),
            )));
        }
        (Some(Importing | Claimed), Some(to)) if to == claimer => return Ok(Step::Unchanged),
        _ if connected => return Err(ClaimRefused::Connected),
        _ => {}
    }
    Ok(Step::Record(moved(space, standing, Claimed, Some(claimer))))
}

/// The machine other than `claimer` that a hand-over standing as
/// `standing` hands its space to: one released to a machine, one that asked
/// a machine to continue it, and one that machine imports. Every claim of
/// another machine is refused while it stands.
pub(crate) fn handed_elsewhere<'s>(
    standing: &'s Standing,
    claimer: &MemberId,
) -> Option<&'s MemberId> {
    use HandoverState::{Continuing, Importing, Released};
    match standing.state {
        Released | Continuing | Importing => standing.handover.to.as_ref(),
        _ => None,
    }
    .filter(|to| *to != claimer)
}

#[cfg(test)]
mod tests;
