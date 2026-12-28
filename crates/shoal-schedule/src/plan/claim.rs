//! What each entry may claim of the machine beside the agents, which stay
//! for as long as they like. A forecast's room above likely demand never asks
//! for more than they leave.
use super::{Agents, Need, Room, Waiting, ledger::Ledger};

#[derive(Debug)]
pub(super) enum Claim {
    /// All it is forecast to need.
    Whole(Need),
    /// Its likely demand, and of the room above that what the agents leave.
    Capped(Need),
    /// The agents leave `short` bytes too little for its likely demand.
    NoRoom { short: u64 },
    /// Its likely demand is larger than the machine.
    TooLarge,
}

pub(super) fn claims(room: Room, waiting: &[Waiting]) -> Vec<Claim> {
    let machine = Ledger::new(Room {
        agents: Agents::default(),
        ..room
    });
    let beside_agents = Ledger::new(room.beside_agents());
    let claim = |entry: &Waiting| {
        if beside_agents.fits_in_the_end(&entry.need) {
            return Claim::Whole(entry.need.clone());
        }
        match (
            beside_agents.capped(&entry.need),
            machine.capped(&entry.need),
        ) {
            (Ok(need), _) => Claim::Capped(need),
            (Err(short), Ok(_)) => Claim::NoRoom { short },
            (Err(_), Err(_)) => Claim::TooLarge,
        }
    };
    waiting.iter().map(claim).collect()
}
