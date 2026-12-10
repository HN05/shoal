use anyhow::Result;
use shoal_protocol::{
    caffeine::{Caffeine, CaffeineEnd, KeepAwakeState},
    keep_awake::KeepAwake,
    protocol::MachineMethod,
};

use crate::connection::{Daemon, request};

/// Put `level` in effect on the joined machine `machine` names by its name
/// or ID, or on this one, until it `ends`.
pub async fn caffeinate(
    daemon: &impl Daemon,
    machine: Option<String>,
    level: KeepAwake,
    ends: CaffeineEnd,
) -> Result<Caffeine> {
    let method = MachineMethod::CaffeinateMachine {
        machine,
        level,
        ends,
    };
    request(daemon, method).await
}

pub async fn keep_awake(daemon: &impl Daemon, machine: Option<String>) -> Result<KeepAwakeState> {
    request(daemon, MachineMethod::ReadKeepAwake { machine }).await
}
