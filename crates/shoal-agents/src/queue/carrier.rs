//! Who carries out an admitted restore: the stopped agent's waiting wrapper,
//! the place a terminal restored where the agent ran, or the daemon once
//! neither is left.
use shoal_ids::execution_ids::ExecutionId;
use std::collections::HashSet;

use crate::Agents;

/// What restores an agent once admission lets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carrier {
    /// Its wrapper, which waits over its link with every process of the
    /// agent stopped.
    Wrapper,
    /// The place it ran in, which a terminal restored after the agent's
    /// wrapper ended, and whose Shoal process waits over its link.
    Place,
    /// The daemon, which starts it in a new place.
    Daemon,
}

/// The links that wait to restore their agent, read once for an admission
/// pass.
pub struct Carriers {
    links: HashSet<ExecutionId>,
    places: HashSet<ExecutionId>,
}

impl Carriers {
    /// What carries out the restore of `execution`, which the daemon starts
    /// when `started_here` unless a restored place takes it over; none while
    /// its wrapper still stops the agent's processes or has no link, since
    /// nothing could restore it then.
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
    /// The carriers of the queued restores as they stand now.
    pub fn carriers(&self) -> Carriers {
        Carriers {
            links: self.agent_queue.restore_links(),
            places: self.agent_queue.place_links(),
        }
    }
}
