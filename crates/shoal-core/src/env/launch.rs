//! What the process that started this one handed it for its own launch, and
//! what this process hands down to the processes it starts.
use shoal_ids::queue_entry_ids::QueueEntryId;

use super::{
    DAEMON_HANDOFF, ENDS_SESSION, Environment, OPENED_CHAT_PLACE, PLACE_PLAN, QUEUE_ENTRY,
    RELEASE_INVOKED, RELEASE_INVOKED_IDENTITY, RELEASE_LOCKS,
};

/// Variables a process receives for itself alone, which no process it
/// starts inherits.
const OWN: [&str; 8] = [
    PLACE_PLAN,
    QUEUE_ENTRY,
    OPENED_CHAT_PLACE,
    ENDS_SESSION,
    DAEMON_HANDOFF,
    RELEASE_INVOKED,
    RELEASE_INVOKED_IDENTITY,
    RELEASE_LOCKS,
];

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
            queue_entry: (env.nonempty(QUEUE_ENTRY)).map(|entry| entry.to_owned().into()),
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

/// Give `command` the environment this process hands down: without what it
/// received for itself alone, or the repository of a Git hook that started
/// it, which what it starts never works in, and with the system config file
/// of its Git where it hands that down.
pub fn hand_down(command: &mut std::process::Command) {
    without_own(command);
    for name in crate::git::REPOSITORY_ENV {
        command.env_remove(name);
    }
    command.envs(crate::git::system_config_variable());
}

/// Whether a process this one starts may inherit variable `name`: none of
/// what this process received for itself alone, or a Git hook's
/// repository, as [`hand_down`] leaves them out.
pub fn hands_down(name: &str) -> bool {
    #[cfg(target_os = "macos")]
    if name == super::RESPONSIBILITY_CLAIMED {
        return false;
    }
    !OWN.contains(&name) && !crate::git::REPOSITORY_ENV.contains(&name)
}

/// Keep out of `command` what this process received for itself alone, and
/// nothing else: for a command that must still work in the repository Git
/// names, such as a remote helper's Git, or one that finds the system
/// config [`hand_down`] passes on.
pub fn without_own(command: &mut std::process::Command) {
    for name in OWN {
        command.env_remove(name);
    }
    #[cfg(target_os = "macos")]
    command.env_remove(super::RESPONSIBILITY_CLAIMED);
}

#[cfg(test)]
mod tests;
