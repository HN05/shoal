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
    /// Its machine is back: its link opened or it stays after all.
    Back,
    /// The hub asks `to` to continue it: the machine it placed it on, the
    /// one the workspace a chat follows went to, or the first that
    /// placement chose for a space it kept.
    Continue { to: MemberId },
    /// The call that asked the chosen machine to continue it ended: it
    /// `answered` that the space continues there, which proves its claim,
    /// or not, and the machine `claimed` the space or not, as the directory
    /// says.
    Continued { answered: bool, claimed: bool },
    /// It continues on no other machine, as the workspace a chat follows
    /// stayed.
    Failed,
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
    use HandoverState::{Claimed, Continuing, Kept, Placed, Released};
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
                Some(Released | Continuing) => bail!("space {space} is handed over already"),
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
        // A claim whose answer was lost may still be importing, so the
        // hub asks the machine again rather than let chats follow it.
        // An answered call proves the claim, though the space may since
        // have left the machine that claimed it.
        Event::Continued { answered, claimed } => match (state, answered, claimed) {
            (Some(Continuing), true, _) => Step::Record(moved(space, standing, Claimed, to)),
            (Some(Continuing), false, true) => Step::Unchanged,
            (Some(Continuing), false, false) => Step::Finish,
            _ => Step::Unchanged,
        },
        Event::Failed => match state {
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

/// Where the workspace a chat follows went, as the chat's continuation
/// reads it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Went {
    /// To this machine, which reopened it.
    To(MemberId),
    /// Nowhere: it stays on the machine it would have left.
    Stayed,
    /// Not yet known: its hand-over goes on, or the machine that claimed it
    /// has not reopened it yet.
    Pending,
}

/// Where the workspace a chat follows went, whose hand-over from `from`
/// stands as `standing`, none once it ended, and which the directory lists
/// under `owner`. A claimed workspace went once the directory lists it
/// under its claimer, which reopened it, since the chat opens only in its
/// worktree there.
pub(crate) fn workspace_went(
    standing: Option<&Standing>,
    owner: Option<MemberId>,
    from: &MemberId,
) -> Went {
    match standing {
        Some(standing) if standing.state == HandoverState::Claimed => {
            match (owner, standing.handover.to.as_ref()) {
                (Some(owner), Some(to)) if &owner == to => Went::To(owner),
                _ => Went::Pending,
            }
        }
        Some(_) => Went::Pending,
        None => match owner {
            Some(owner) if &owner != from => Went::To(owner),
            _ => Went::Stayed,
        },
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
    use HandoverState::{Claimed, Continuing, Released};
    let state = standing.map(|standing| standing.state);
    let to = standing.and_then(|standing| standing.handover.to.as_ref());
    match (state, to) {
        // The space stays continuing until the call that asked the claimer
        // to continue it ends, which the chats in its worktree wait for.
        (Some(Continuing), Some(to)) if to == claimer => return Ok(Step::Unchanged),
        (Some(Released | Continuing), Some(to)) if to != claimer => {
            return Err(ClaimRefused::HandedTo(to.clone()));
        }
        (Some(Claimed), Some(to)) if to == claimer => return Ok(Step::Unchanged),
        _ if connected => return Err(ClaimRefused::Connected),
        _ => {}
    }
    Ok(Step::Record(moved(space, standing, Claimed, Some(claimer))))
}

#[cfg(test)]
mod tests;
