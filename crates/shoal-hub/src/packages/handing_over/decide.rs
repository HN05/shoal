//! The decisions that move a space's hand-over on the machine that hands
//! it over: each a pure function of the state its operation records and
//! an event, which returns the next state, or that the hand-over ends.
use super::records::HandingState;
use crate::time::UnixTime;

/// What happens to the hand-over of one of this machine's spaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    /// A hand-over takes the space at `at`, before its final package goes.
    Begin { at: UnixTime },
    /// Its final package reached the hub, which places the space.
    Delivered,
    /// This machine read where the hub sends it, and tells the hub it
    /// leaves it there, which may reach the hub whatever the answer.
    Releasing,
    /// The hub took the release.
    Confirmed,
    /// It stays here: its package did not reach the hub, the hub had
    /// nowhere to send it, or the hub refused the release.
    Stays,
    /// This machine is back: its user came back or its link opened.
    Back,
    /// The hub answered whether a release it never confirmed went through:
    /// whether another machine was chosen.
    Answered { went: bool },
}

/// What a hand-over does on an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// It goes on as it was.
    Unchanged,
    /// It goes on in this state.
    Record(HandingState),
    /// It ends: the space is this machine's again, or the hub's record of
    /// it takes over.
    Finish,
}

/// What `event` does to the hand-over in `state`, none while none runs.
pub(crate) fn decide(state: Option<HandingState>, event: Event) -> Step {
    use HandingState::{Packaging, Placing, Released, Stayed, Unconfirmed};
    match (state, event) {
        (None | Some(Stayed | Packaging | Placing), Event::Begin { .. }) => Step::Record(Packaging),
        (Some(Packaging), Event::Delivered) => Step::Record(Placing),
        (Some(Packaging | Placing), Event::Releasing) => Step::Record(Unconfirmed),
        (Some(Unconfirmed), Event::Confirmed) => Step::Record(Released),
        (Some(Packaging | Placing | Unconfirmed), Event::Stays) => Step::Record(Stayed),
        (Some(Packaging | Placing | Released | Stayed), Event::Back) => Step::Finish,
        (Some(Unconfirmed), Event::Answered { .. }) => Step::Finish,
        _ => Step::Unchanged,
    }
}

/// Whether a space whose hand-over is in `state` may have gone to the hub,
/// so a later hand-over leaves it out until this machine is back. One cut
/// off before its release goes again.
pub(crate) fn went(state: HandingState) -> bool {
    matches!(state, HandingState::Released | HandingState::Unconfirmed)
}

/// Whether a space whose hand-over is in `state` went to the hub or is on
/// its way, so a shutdown's packages leave it to that hand-over.
pub(crate) fn gone(state: HandingState) -> bool {
    state != HandingState::Stayed
}

#[cfg(test)]
mod tests;
