//! Reading the daemon's slow record for a caller.
use std::collections::HashSet;

use anyhow::Result;
use shoal_daemon_base::slow_record;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{slow_units::SlowUnit, time::UnixTime};

use super::{Manager, scope::Caller};

impl Manager {
    /// The slow units that ended at or after `since`, the newest first, as
    /// far as `caller`'s scope reaches: the user reads every unit, and a
    /// space's process those for the spaces it sees and those for none.
    pub(super) async fn slow_units(
        &self,
        caller: Option<&Caller>,
        since: Option<UnixTime>,
    ) -> Result<Vec<SlowUnit>> {
        let record = slow_record::record();
        if caller.is_none() {
            return Ok(record.read(since, |_| true));
        }
        let visible = self.coordination.visible_spaces(self, caller).await?;
        let reached: HashSet<SpaceId> = visible.into_iter().map(|space| space.id).collect();
        Ok(record.read(since, |space| reached.contains(space)))
    }
}

#[cfg(test)]
mod tests;
