use shoal_ids::execution_ids::ExecutionId;
use std::collections::HashSet;

use crate::Agents;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carrier {
    Wrapper,
    Place,
    Daemon,
}

pub struct Carriers {
    links: HashSet<ExecutionId>,
    places: HashSet<ExecutionId>,
}

impl Carriers {
    /// `None` while its wrapper still stops the agent's processes or has no
    /// link, since nothing could restore it then.
    pub fn of(&self, started_here: bool, execution: &ExecutionId) -> Option<Carrier> {
        if started_here {
            match self.places.contains(execution) {
                true => Some(Carrier::Place),
                false => Some(Carrier::Daemon),
            }
        } else if self.links.contains(execution) {
            Some(Carrier::Wrapper)
        } else {
            None
        }
    }
}

impl Agents {
    pub fn carriers(&self) -> Carriers {
        Carriers {
            links: self.agent_queue.restore_links(),
            places: self.agent_queue.place_links(),
        }
    }
}
