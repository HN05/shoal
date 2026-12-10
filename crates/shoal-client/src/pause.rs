use anyhow::Result;
use shoal_protocol::{
    pause::{Paused, Unpaused},
    protocol::MachineMethod,
};

use crate::connection::{Daemon, request};

pub async fn pause(daemon: &impl Daemon, machine: Option<String>) -> Result<Paused> {
    request(daemon, MachineMethod::PauseMachine { machine }).await
}

pub async fn unpause(daemon: &impl Daemon, machine: Option<String>) -> Result<Unpaused> {
    request(daemon, MachineMethod::UnpauseMachine { machine }).await
}
