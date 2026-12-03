//! The decisions of a move on its source: pure functions of how far it got
//! and an event, which return where it goes next.
use crate::time::UnixTime;
use crate::transfer::{MoveDestination, MovePhase};

/// What happens to a move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Its package is written, and the move goes on to the phase given,
    /// which its destination decides with [`packed`].
    Packed(MovePhase),
    /// The joined machine that started it read the whole of its package.
    ReadWhole,
    /// Its destination has its package.
    Delivered,
    /// Nothing of its package left this machine.
    Unread,
}

/// Where a move goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// It stays where it is, its record taking what the event says.
    Stay,
    Move(MovePhase),
    /// The event comes too late for where it is.
    Refuse,
}

/// How the move that stands at `phase` takes `event`. A step that repeats,
/// as after a request's answer went missing, stays where its first run
/// left the move.
pub fn decide(phase: MovePhase, event: &Event) -> Next {
    use MovePhase::{Delivered, Delivering, Packing};
    match (phase, event) {
        (Packing, Event::Packed(to)) if *to == Packing => Next::Stay,
        (Packing, Event::Packed(to)) => Next::Move(*to),
        (Delivering | Delivered, Event::Packed(_)) => Next::Refuse,
        (Packing, Event::ReadWhole) => Next::Move(Delivering),
        (Delivering | Delivered, Event::ReadWhole) => Next::Stay,
        (Packing | Delivering, Event::Delivered) => Next::Move(Delivered),
        (Delivered, Event::Delivered) => Next::Stay,
        (Packing, Event::Unread) => Next::Stay,
        (Delivering, Event::Unread) => Next::Move(Packing),
        (Delivered, Event::Unread) => Next::Refuse,
    }
}

/// Where a move to `destination` goes once its package is written. A file
/// holds the package once written. Another machine, or the command that
/// copies it to its standard output, has it once it took it. The machine a
/// held package waits for has nothing of it until it read the whole
/// package.
pub fn packed(destination: &MoveDestination) -> MovePhase {
    match destination {
        MoveDestination::File { .. } | MoveDestination::Directory { .. } => MovePhase::Delivered,
        MoveDestination::Ssh(_) | MoveDestination::Machine(_) | MoveDestination::Client { .. } => {
            MovePhase::Delivering
        }
        MoveDestination::Held => MovePhase::Packing,
    }
}

/// Whether a move to `destination` waits at `now` for the joined machine
/// that started it, which may still read its package until `held_until`.
pub fn waits_for_reader(
    destination: &MoveDestination,
    held_until: Option<UnixTime>,
    now: UnixTime,
) -> bool {
    *destination == MoveDestination::Held && held_until.is_some_and(|until| until > now)
}

#[cfg(test)]
mod tests;
