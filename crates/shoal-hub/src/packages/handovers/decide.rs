use anyhow::{Result, bail};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::operations::OperationId;

use super::records::{Handover, HandoverState};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Standing {
    pub state: HandoverState,
    pub handover: Handover,
}

#[derive(Debug, Clone)]
pub(crate) enum Event {
    Placed {
        handover: Handover,
    },
    TakenOver {
        connected: bool,
    },
    Unanswered,
    Released {
        handover: OperationId,
    },
    Back,
    Continue {
        to: MemberId,
    },
    Continued {
        answered: bool,
    },
    /// The machine whose bid won the space has no room for it any more.
    Refused,
    Arrived {
        on: MemberId,
    },
    Retired,
    Returned,
    Revoked,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Step {
    Unchanged,
    Record(Standing),
    Replace(Standing),
    Finish,
}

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
        Event::TakenOver { connected: true } => {
            bail!("the machine of space {space} is connected again, so the space stays there")
        }
        Event::TakenOver { connected: false } => {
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
        Event::Refused => match state {
            Some(Continuing) => Step::Record(moved(space, standing, Released, None)),
            _ => Step::Unchanged,
        },
        Event::Arrived { on } => match state {
            Some(Importing) if to == Some(&on) => Step::Record(moved(space, standing, Claimed, to)),
            _ => Step::Unchanged,
        },
        Event::Retired | Event::Returned => match state {
            Some(Claimed) => Step::Finish,
            _ => Step::Unchanged,
        },
        Event::Revoked => match state {
            Some(_) => Step::Finish,
            None => Step::Unchanged,
        },
    })
}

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

/// What the machine a space was taken over from owes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owed {
    Retirement,
    /// It claims the space back, and its report ends the takeover.
    Report,
    /// The space is listed there and no machine claims it, as once the
    /// takeover's claim was abandoned, so the takeover ends now.
    Nothing,
}

/// The machine that took the space over is listed only once it reports, so a
/// listing alone owes nothing only while no other machine claims it.
pub(crate) fn owed(
    member: &MemberId,
    claimant: Option<&MemberId>,
    listed: Option<&MemberId>,
) -> Owed {
    match claimant {
        Some(claimant) if claimant == member => Owed::Report,
        Some(_) => Owed::Retirement,
        None if listed == Some(member) => Owed::Nothing,
        None => Owed::Retirement,
    }
}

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

pub(crate) fn continues(standing: &Standing) -> bool {
    use HandoverState::{Continuing, Importing};
    matches!(standing.state, Continuing | Importing)
}

pub(crate) fn continues_on(standing: &Standing, to: &MemberId) -> bool {
    continues(standing) && standing.handover.to.as_ref() == Some(to)
}

pub(crate) fn pools(step: &Step) -> bool {
    match step {
        Step::Unchanged => true,
        Step::Record(standing) | Step::Replace(standing) => carried_on(standing),
        Step::Finish => false,
    }
}

pub(crate) fn carried_on(standing: &Standing) -> bool {
    matches!(
        standing.state,
        HandoverState::Released | HandoverState::Continuing | HandoverState::Importing
    )
}

/// Whether the machine the hand-over is from gave the space up, so what
/// the hub holds for the space waits for the machine it goes to.
pub(crate) fn given_up(standing: &Standing) -> bool {
    carried_on(standing) || standing.state == HandoverState::Claimed
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ClaimRefused {
    HandedTo(MemberId),
    Connected,
}

/// A placement its machine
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
