use anyhow::Result;
use shoal_protocol::{
    caffeine::{Caffeine, KeepAwakeState},
    keep_awake::KeepAwake,
    protocol::MachineMethod,
    time::UnixTime,
};

use crate::connection::{Daemon, request};

/// Put `level` in effect on the joined machine `machine` names by its name
/// or ID, or on this one, `until` then, or until that machine next wakes.
pub async fn caffeinate(
    daemon: &impl Daemon,
    machine: Option<String>,
    level: KeepAwake,
    until: Option<UnixTime>,
) -> Result<Caffeine> {
    let method = MachineMethod::CaffeinateMachine {
        machine,
        level,
        until,
    };
    request(daemon, method).await
}

pub async fn keep_awake(daemon: &impl Daemon, machine: Option<String>) -> Result<KeepAwakeState> {
    request(daemon, MachineMethod::ReadKeepAwake { machine }).await
}
