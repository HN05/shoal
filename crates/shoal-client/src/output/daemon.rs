//! What `shoal daemon` prints.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::one_of;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    protocol::{DaemonStatus, Work},
    sessions::HostName,
};

/// An installed daemon service, running.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Installed {
    pub running: bool,
    pub service_file: PathBuf,
    /// The global config.
    pub config: PathBuf,
    /// Whether the install wrote the global config.
    pub config_created: bool,
    /// The line that sets up shell integration.
    pub shell_init: String,
    pub installed_terminal_hosts: Vec<HostName>,
    /// Whether the install changed the definition of a daemon that kept
    /// running, which keeps its old settings until `shoal daemon restart`.
    pub restart_needed: bool,
    /// The `PATH` the service gives the daemon.
    pub path: String,
    /// The agents the global config defines whose tools that `PATH` finds;
    /// none while the config does not load.
    pub path_agents: Option<Vec<String>>,
    /// Whether systemd keeps the daemon running after the user's last
    /// session ends; none on macOS and where `loginctl` cannot tell.
    pub linger: Option<bool>,
}

/// Whether a daemon runs, and its status when it answers.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Status {
    pub running: bool,
    pub daemon: Option<DaemonStatus>,
    pub socket: PathBuf,
}

/// A daemon started, or stopped with whether work it stopped waits for
/// `shoal resume` and in which spaces, after the work in progress its exit
/// waited for.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Running {
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_work: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stopped_spaces: Vec<SpaceNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waited_for: Vec<Work>,
}

/// A daemon left running, since its exit would cut off the work in progress
/// in `blocked_by`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Kept {
    pub running: bool,
    pub blocked_by: Vec<Work>,
}

/// A daemon that reread the global config.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Reloaded {
    pub reloaded: bool,
}

/// A packaged config installed as the global config.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ConfigInstalled {
    pub name: String,
    pub config: PathBuf,
    /// The previous config, kept.
    pub backup: Option<PathBuf>,
    pub daemon_reloaded: bool,
}

one_of! {
    /// What `shoal daemon install` prints: the service it installed, or the
    /// definition a dry run would install.
    pub enum DaemonInstall {
        Installed(Installed),
        Definition(shoal_protocol::service::Definition),
    }
}

one_of! {
    /// What `shoal daemon start` prints: the daemon it started, or the
    /// service it installed first.
    pub enum DaemonStart {
        Installed(Installed),
        Started(Running),
    }
}

one_of! {
    /// What `shoal daemon stop` and `restart` print: the daemon they stopped
    /// or restarted, or left running.
    pub enum DaemonExit {
        Kept(Kept),
        Exited(Running),
    }
}

one_of! {
    /// A line `shoal daemon dump` prints: an entry of the log, or with
    /// `--records` the live state's sequence number and then each record.
    /// A sequence number alone reads as either, so it comes last.
    pub enum Dumped {
        Entry(shoal_protocol::change_log::Entry),
        Record(shoal_protocol::change_log::Record),
        StateAt(shoal_protocol::change_log::StateAt),
    }
}
