//! Caffeinating this machine, or another joined machine where the hub
//! carries the request. `docs/design/power.md` says why only the user does.
use anyhow::{Context as _, Result};
use shoal_protocol::{
    caffeine::{Caffeine, KeepAwakeState},
    keep_awake::KeepAwake,
    protocol::MachineMethod,
    time::UnixTime,
};

use super::manager::Manager;

impl Manager {
    /// Put `level` in effect as the `keep_awake` of the joined machine
    /// `machine` names, or of this one, `until` then or until that machine
    /// next wakes.
    pub(super) async fn caffeinate(
        &self,
        machine: Option<&str>,
        level: KeepAwake,
        until: Option<UnixTime>,
    ) -> Result<Caffeine> {
        if let Some(machine) = self.hub.other_machine(self, machine).await? {
            let method = MachineMethod::CaffeinateMachine {
                machine: None,
                level,
                until,
            };
            let body = (self.ask_machine(&machine, method).await)
                .with_context(|| format!("caffeinate machine {}", machine.name))?;
            return Caffeine::try_from(body);
        }
        self.agents.caffeinate(level, until).await
    }

    /// The `keep_awake` level of the joined machine `machine` names, or of
    /// this one, and its caffeine.
    pub(super) async fn keep_awake(&self, machine: Option<&str>) -> Result<KeepAwakeState> {
        if let Some(machine) = self.hub.other_machine(self, machine).await? {
            let method = MachineMethod::ReadKeepAwake { machine: None };
            let body = (self.ask_machine(&machine, method).await)
                .with_context(|| format!("read keep_awake of machine {}", machine.name))?;
            return KeepAwakeState::try_from(body);
        }
        Ok(self.agents.keep_awake_state())
    }
}
