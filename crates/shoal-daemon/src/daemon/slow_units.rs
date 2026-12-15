//! Reading the daemon's slow record for a caller, or another joined
//! machine's where the hub carries the request.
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
    /// The slow units of the joined machine `machine` names, or of this
    /// one, that ended at or after `since`, the newest first, as far as
    /// `caller`'s scope reaches there.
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

    /// This machine's slow units that ended at or after `since`, the newest
    /// first: the user reads every unit, and a space's process those for
    /// the spaces it sees and those for none.
    async fn own_slow_units(
        &self,
        caller: &Caller,
        since: Option<UnixTime>,
    ) -> Result<Vec<SlowUnit>> {
        let record = &self.slow_record;
        if caller.controls_every_space() {
            return Ok(record.read(since, |_| true));
        }
        let visible = (self.coordination)
            .visible_spaces(self, caller, Need::ReadControlled(Reading::Only))
            .await?;
        let reached: HashSet<SpaceId> = visible.into_iter().map(|space| space.id).collect();
        Ok(record.read(since, |space| reached.contains(space)))
    }
}

#[cfg(test)]
mod tests;
