use super::records::HandingState;
use crate::time::UnixTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    Begin {
        at: UnixTime,
    },
    Delivered,
    /// The word that this machine leaves the space may reach the hub whatever
    /// the answer.
    Releasing,
    Confirmed,
    Stays,
    Back,
    Answered {
        went: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Unchanged,
    Record(HandingState),
    Finish,
}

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

/// A later hand-over leaves it out until this machine is back. One cut
/// off before its release goes again.
pub(crate) fn went(state: HandingState) -> bool {
    matches!(state, HandingState::Released | HandingState::Unconfirmed)
}

/// A shutdown's packages leave such a space to its hand-over.
pub(crate) fn gone(state: HandingState) -> bool {
    state != HandingState::Stayed
}

#[cfg(test)]
mod tests;
