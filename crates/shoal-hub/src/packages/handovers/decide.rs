//! The decisions that move a space's hand-over on the hub: each a pure
//! function of the hand-over as the store records it and an event, which
//! returns its next state, or that it ends.
use anyhow::{Result, bail};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};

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
    /// That machine never read where the hub places it.
    Unanswered,
    /// Its machine leaves it to the hub. `workspace` says how the hand-over
    /// of the workspace a chat follows stands, none once it ended.
    Released { workspace: Option<HandoverState> },
    /// Its machine is back: its link opened, it stays after all, or it asks
    /// whether a release the hub never confirmed went. It keeps each space
    /// the hub chose no machine for.
    Back,
    /// The hub asks `to` to continue it: the machine it placed it on, the
    /// one the workspace a chat follows went to, or the first that
    /// placement chose for a space it kept.
    Continue { to: MemberId },
    /// The call that asked the chosen machine to continue it ended, with
    /// its answer that the space continues there, or without one.
    Continued { answered: bool },
    /// The machine `on` reported the space as its own, which ends the
    /// import its claim began there.
    Arrived { on: MemberId },
    /// The workspace a chat follows went to `to`, which continues the chat
    /// too.
    Followed { to: MemberId },
    /// The workspace a chat follows stayed, and so does the chat.
    Stayed,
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

/// What `event` does to `standing`, the hand-over of the space `space`
/// from a machine, none before one started. Refuses a placement or a
/// release the hand-over does not allow.
pub(crate) fn decide(space: &SpaceId, standing: Option<&Standing>, event: Event) -> Result<Step> {
    use HandoverState::{Claimed, Continuing, Importing, Kept, Placed, Released};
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
        Event::Unanswered | Event::Back => match state {
            Some(Placed | Kept) => Step::Finish,
            Some(Released) if to.is_none() => Step::Finish,
            _ => Step::Unchanged,
        },
        Event::Released { workspace } => match (state, workspace) {
            (Some(Placed | Kept), Some(Placed | Kept)) => {
                bail!("the workspace whose worktree space {space} runs in was not released")
            }
            (Some(Placed | Kept), _) => Step::Record(moved(space, standing, Released, to)),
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
        Event::Followed { to: workspace_went } => match state {
            Some(Released)
                if standing.is_some_and(|standing| standing.handover.within.is_some()) =>
            {
                Step::Record(moved(space, standing, Continuing, Some(&workspace_went)))
            }
            _ => Step::Unchanged,
        },
        Event::Stayed => match state {
            Some(Released) => Step::Finish,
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

/// Whether a background task carries the hand-over `standing` on: one
/// released, but a chat's, which its workspace moves on, or one whose
/// continuation a call carries.
pub(crate) fn carried_on(standing: &Standing) -> bool {
    match standing.state {
        HandoverState::Released => standing.handover.within.is_none(),
        HandoverState::Continuing | HandoverState::Importing => true,
        _ => false,
    }
}

/// What the hand-over of a chat in the worktree of a workspace does once
/// that workspace's hand-over from the same machine stands as `workspace`,
/// none once it ended: the chat goes where the workspace went once another
/// machine has it, and stays once it stayed.
pub(crate) fn follow(workspace: Option<&Standing>) -> Option<Event> {
    match workspace {
        Some(workspace) if workspace.state == HandoverState::Claimed => {
            let to = workspace.handover.to.clone()?;
            Some(Event::Followed { to })
        }
        Some(_) => None,
        None => Some(Event::Stayed),
    }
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
    use HandoverState::{Claimed, Continuing, Importing, Released};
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
        (Some(Released | Continuing | Importing), Some(to)) if to != claimer => {
            return Err(ClaimRefused::HandedTo(to.clone()));
        }
        (Some(Importing | Claimed), Some(to)) if to == claimer => return Ok(Step::Unchanged),
        _ if connected => return Err(ClaimRefused::Connected),
        _ => {}
    }
    Ok(Step::Record(moved(space, standing, Claimed, Some(claimer))))
}

#[cfg(test)]
mod tests;
