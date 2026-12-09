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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub queue_entry: Option<QueueEntryId>,
    pub ends_session: bool,
    pub opened_chat_place: bool,
}

impl Launch {
    pub fn handed(env: &Environment) -> Self {
        Self {
            queue_entry: (env.nonempty(QUEUE_ENTRY)).map(|entry| entry.to_owned().into()),
            ends_session: env.is_nonempty(ENDS_SESSION),
            opened_chat_place: env.is_nonempty(OPENED_CHAT_PLACE),
        }
    }

    pub fn in_slot_of(self, entry: QueueEntryId) -> Self {
        Self {
            queue_entry: Some(entry),
            ..self
        }
    }

    /// A session that this process ends reads only success.
    pub fn session_exit_code(&self, code: i32) -> i32 {
        if self.ends_session { 0 } else { code }
    }
}

/// What this process starts never works in the repository of a Git hook that
/// started it.
pub fn hand_down(command: &mut std::process::Command) {
    without_own(command);
    for name in super::git::REPOSITORY_ENV {
        command.env_remove(name);
    }
    command.envs(super::git::system_config_variable());
}

pub fn hands_down(name: &str) -> bool {
    #[cfg(target_os = "macos")]
    if name == super::RESPONSIBILITY_CLAIMED {
        return false;
    }
    !OWN.contains(&name) && !super::git::REPOSITORY_ENV.contains(&name)
}

/// For a command that must still work in the repository Git names, such as a
/// remote helper's Git.
pub fn without_own(command: &mut std::process::Command) {
    for name in OWN {
        command.env_remove(name);
    }
    #[cfg(target_os = "macos")]
    command.env_remove(super::RESPONSIBILITY_CLAIMED);
}

#[cfg(test)]
mod tests;
