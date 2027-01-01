use shoal_daemon_base::callers::reach::{Need, Reading};
use std::collections::HashSet;

use anyhow::{Context as _, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    protocol::{DaemonMethod, Operation},
    slow_units::SlowUnit,
    time::UnixTime,
};

use super::{Manager, scope::Caller};
use shoal_daemon_base::callers::Requester;

impl Manager {
    pub(super) async fn slow_units(
        &self,
        caller: &Caller,
        since: Option<UnixTime>,
        machine: Option<&str>,
    ) -> Result<Vec<SlowUnit>> {
        let Some(machine) = self.hub.other_machine(self, machine).await? else {
            return self.own_slow_units(caller, since).await;
        };
        let method = DaemonMethod::SlowUnits {
            since,
            machine: None,
        };
        let asked = self
            .hub
            .ask_machine(self, &machine, Operation::Daemon(method), caller);
        let body = (asked.await)
            .with_context(|| format!("read the slow record of machine {}", machine.name))?;
        Vec::try_from(body)
    }

    async fn own_slow_units(
        &self,
        caller: &Caller,
        since: Option<UnixTime>,
    ) -> Result<Vec<SlowUnit>> {
        if caller.controls_every_space() {
            return Ok(self.slow_work(since, |_| true));
        }
        let visible = (self.coordination)
            .visible_spaces(self, caller, Need::ReadControlled(Reading::Only))
            .await?;
        let reached: HashSet<SpaceId> = visible.into_iter().map(|space| space.id).collect();
        Ok(self.slow_work(since, |space| reached.contains(space)))
    }

    fn slow_work(
        &self,
        since: Option<UnixTime>,
        reaches: impl Fn(&SpaceId) -> bool,
    ) -> Vec<SlowUnit> {
        let mut units = self.gates.slow_waits(&reaches);
        units.extend(self.slow_record.read(since, reaches));
        units
    }
}

#[cfg(test)]
mod tests;
