//! Whether the caller of a start runs or attaches to its agent: what its
//! terminal reports, and what the daemon decides of it.
//! `docs/design/spaces.md` (What the CLI keeps) describes the split.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Launch;
use crate::sessions::HostName;

/// What only the terminal a start is made in holds, which the daemon
/// places the start's agent by.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Terminal {
    /// Run the agent in this terminal, as `--here` asks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub here: bool,
    /// Focus the agent's new place whatever the `focus` setting says, as
    /// `--focus` asks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focus: bool,
    /// A user is on its stdin and stderr.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attended: bool,
    /// Its stdin and stdout are a terminal, which a terminal no host serves
    /// opens the default host's places for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shows: bool,
    /// The process runs in a place a host opened for it, which keeps the
    /// work it starts in place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_place: bool,
    /// The hosts whose environment serves it, in the order they claim it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<HostName>,
    /// The hosts whose new sessions it can attach to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attaching: Vec<HostName>,
}

/// Where the agent of a start runs when it runs in its caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "attach", rename_all = "snake_case")]
pub enum Attach {
    /// In the caller's terminal, or in its process for an agent that runs
    /// its own way, which leaves it at once.
    Here,
    /// In a new place beside the caller's terminal, `focused` or in the
    /// background, else here.
    Beside { focused: bool },
}

/// How the caller of a settled start runs or attaches to its agent, and
/// what the launch it sends carries of that.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Placing {
    /// Where the caller runs the agent; none leaves it to the daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<Attach>,
    /// The caller attaches its terminal to the agent on the other machine
    /// the launch names, through that machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elsewhere: bool,
    /// The launch's `here`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub here: bool,
    /// The agent runs only on this machine, whatever the launch named.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_this_machine: bool,
    /// The user waits for the agent, which skips the queue.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    /// The launch's `unplaceable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unplaceable: Option<String>,
}

impl Placing {
    /// Put the placing into the `launch` its caller sends, keeping what the
    /// launch's own flags ask, such as `--now`.
    pub fn apply(&self, launch: &mut Launch) {
        launch.here |= self.here;
        launch.needs_this_machine |= self.needs_this_machine;
        launch.now |= self.now;
        launch.unplaceable = self.unplaceable.clone();
    }
}

#[cfg(test)]
mod tests;
