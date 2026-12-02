//! What the process that started this one handed it for its own launch, and
//! how its children go without it.
use shoal_ids::queue_entry_ids::QueueEntryId;

use super::{ENDS_SESSION, Environment, OPENED_CHAT_PLACE, PLACE_PLAN, QUEUE_ENTRY};

/// Variables a process receives for itself alone, which no process it
/// starts inherits.
const OWN: [&str; 4] = [PLACE_PLAN, QUEUE_ENTRY, OPENED_CHAT_PLACE, ENDS_SESSION];

/// What the process that started this one handed it for the agent or shell
/// it launches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// The queue entry whose slot the agent this process launches takes.
    pub queue_entry: Option<QueueEntryId>,
    /// Whether this process ends the session it runs in.
    pub ends_session: bool,
    /// Whether the chat this process starts runs in a place Shoal opened
    /// for it, which it records as its own so its removal closes the place.
    pub opened_chat_place: bool,
}

impl Launch {
    /// What `env`, the environment this process inherited, hands it.
    pub fn handed(env: &Environment) -> Self {
        Self {
            queue_entry: (env.nonempty(QUEUE_ENTRY))
                .map(|entry| QueueEntryId::from(entry.to_owned())),
            ends_session: env.is_nonempty(ENDS_SESSION),
            opened_chat_place: env.is_nonempty(OPENED_CHAT_PLACE),
        }
    }

    /// This launch taking the slot of `entry`, the queue entry whose agent
    /// it starts.
    pub fn in_slot_of(self, entry: QueueEntryId) -> Self {
        Self {
            queue_entry: Some(entry),
            ..self
        }
    }

    /// The exit status to report for `code`, the exit of the agent or shell
    /// this process ran: success when that ends its session, which reads
    /// only success.
    pub fn session_exit_code(&self, code: i32) -> i32 {
        if self.ends_session { 0 } else { code }
    }
}

/// Keep what was handed to this process alone out of `command`'s
/// environment.
pub fn withhold_own(command: &mut std::process::Command) {
    for name in OWN {
        command.env_remove(name);
    }
}

#[cfg(test)]
mod tests;
