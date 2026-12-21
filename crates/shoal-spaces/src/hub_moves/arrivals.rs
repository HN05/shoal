use std::collections::{HashMap, HashSet};

use shoal_ids::{move_tickets::MoveTicket, space_ids::SpaceId};

#[derive(Default)]
pub(crate) struct Arrivals(std::sync::Mutex<HashMap<MoveTicket, Arrival>>);

struct Arrival {
    from: String,
    claimed: HashSet<SpaceId>,
}

impl Arrivals {
    pub(crate) fn expect(&self, ticket: &MoveTicket, from: &str) -> Expected<'_> {
        let arrival = Arrival {
            from: from.to_owned(),
            claimed: HashSet::new(),
        };
        self.0.lock().unwrap().insert(ticket.clone(), arrival);
        Expected(self, ticket.clone())
    }

    pub(crate) fn claimed(&self, ticket: &MoveTicket, id: &SpaceId) {
        if let Some(arrival) = self.0.lock().unwrap().get_mut(ticket) {
            arrival.claimed.insert(id.clone());
        }
    }

    pub(crate) fn opened(&self, id: &SpaceId) -> Option<String> {
        let mut arrivals = self.0.lock().unwrap();
        (arrivals.values_mut())
            .find_map(|arrival| arrival.claimed.remove(id).then(|| arrival.from.clone()))
    }
}

pub(crate) struct Expected<'a>(&'a Arrivals, MoveTicket);

impl Drop for Expected<'_> {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().remove(&self.1);
    }
}

#[cfg(test)]
mod tests;
