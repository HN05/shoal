//! The bids for tasks of the hub's pool `shoal queue` lists, with what each
//! reserves on its machine.
use shoal_protocol::{
    model::{BidReservation, PoolBid},
    queue::holds::size_label,
};

use super::{Cell, aligned, number_cell};
use crate::cli::output::{Palette, Style};

/// A heading, then a row for each of `bids`, none without any.
pub fn pool_bid_lines(bids: &[PoolBid], palette: Palette) -> Vec<String> {
    if bids.is_empty() {
        return Vec::new();
    }
    let cells = (bids.iter()).map(|bid| -> [Cell; 5] {
        [
            number_cell(bid.number),
            (bid.name.to_string(), Some(Style::Heading)),
            (
                bid.job.clone().unwrap_or_else(|| bid.kind.to_string()),
                None,
            ),
            (bid.machine.name.clone(), None),
            (reserves(bid.reserves), None),
        ]
    });
    let rows = aligned(cells.collect(), palette);
    std::iter::once("Pool bids".to_owned())
        .chain(rows)
        .collect()
}

fn reserves(reserves: BidReservation) -> String {
    match reserves {
        BidReservation::Job { memory } => {
            format!("reserves a job slot and {}", size_label(memory.0))
        }
        BidReservation::AgentSlot => "reserves an agent slot".to_owned(),
        BidReservation::LightAgent => "light agent, reserves no slot".to_owned(),
    }
}

#[cfg(test)]
mod tests;
