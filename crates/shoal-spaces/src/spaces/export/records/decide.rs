use crate::time::UnixTime;
use crate::transfer::{MoveDestination, MovePhase};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Packed(MovePhase),
    ReadWhole,
    Delivered,
    Unread,
    ArrivalUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    Move(MovePhase),
    Refuse,
}

/// A step that repeats, as after a request's answer went missing, stays where
/// its first run left the move.
pub fn decide(phase: MovePhase, event: &Event) -> Next {
    use MovePhase::{Delivered, Delivering, Packing, Settling, Waiting};
    match (phase, event) {
        (Packing, Event::Packed(Packing)) => Next::Stay,
        (Packing, Event::Packed(to @ (Delivering | Delivered))) => Next::Move(*to),
        (Packing, Event::ReadWhole) => Next::Move(Delivering),
        (Delivering | Delivered, Event::ReadWhole) => Next::Stay,
        (Packing | Delivering | Settling, Event::Delivered) => Next::Move(Delivered),
        (Delivered, Event::Delivered) => Next::Stay,
        (Packing, Event::Unread) => Next::Stay,
        (Delivering, Event::Unread) => Next::Move(Packing),
        (Delivering, Event::ArrivalUnknown) => Next::Move(Settling),
        (Settling | Delivered, Event::ArrivalUnknown) => Next::Stay,
        // Nothing of a waiting move has happened yet, and what left this
        // machine cannot be packed or unread again.
        (Waiting, _)
        | (Packing, Event::Packed(Waiting | Settling))
        | (Delivering | Settling | Delivered, Event::Packed(_))
        | (Settling, Event::ReadWhole | Event::Unread)
        | (Delivered, Event::Unread)
        | (Packing, Event::ArrivalUnknown) => Next::Refuse,
    }
}

/// The machine a held package waits for has nothing of it until it read the
/// whole package.
pub fn packed(destination: &MoveDestination) -> MovePhase {
    match destination {
        MoveDestination::File { .. } | MoveDestination::Directory { .. } => MovePhase::Delivered,
        MoveDestination::Ssh(_) | MoveDestination::Machine(_) | MoveDestination::Client { .. } => {
            MovePhase::Delivering
        }
        MoveDestination::Held => MovePhase::Packing,
    }
}

pub fn waits_for_reader(
    destination: &MoveDestination,
    held_until: Option<UnixTime>,
    now: UnixTime,
) -> bool {
    destination.read_by_its_starter() && held_until.is_some_and(|until| until > now)
}

#[cfg(test)]
mod tests;
