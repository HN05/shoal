use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::one_of;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    protocol::{DaemonStatus, Work},
    sessions::HostName,
};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Installed {
    pub running: bool,
    pub service_file: PathBuf,
    pub config: PathBuf,
    pub config_created: bool,
    pub shell_init: String,
    pub installed_terminal_hosts: Vec<HostName>,
    pub restart_needed: bool,
    pub path: String,
    /// The agents the global config defines whose tools that `PATH` finds;
    /// none while the config does not load.
    pub path_agents: Option<Vec<String>>,
    /// Whether systemd keeps the daemon running after the user's last
    /// session ends; none on macOS and where `loginctl` cannot tell.
    pub linger: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Status {
    pub running: bool,
    pub daemon: Option<DaemonStatus>,
    pub socket: PathBuf,
}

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

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Kept {
    pub running: bool,
    pub blocked_by: Vec<Work>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Reloaded {
    pub reloaded: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ConfigInstalled {
    pub name: String,
    pub config: PathBuf,
    pub backup: Option<PathBuf>,
    pub daemon_reloaded: bool,
}

one_of! {
    pub enum DaemonInstall {
        Installed(Installed),
        Definition(shoal_protocol::service::Definition),
    }
}

one_of! {
    pub enum DaemonStart {
        Installed(Installed),
        Started(Running),
    }
}

one_of! {
    pub enum DaemonExit {
        Kept(Kept),
        Exited(Running),
    }
}

one_of! {
    /// A sequence number alone reads as either, so it comes last.
    pub enum Dumped {
        Entry(shoal_protocol::change_log::Entry),
        Record(shoal_protocol::change_log::Record),
        StateAt(shoal_protocol::change_log::StateAt),
    }
}
