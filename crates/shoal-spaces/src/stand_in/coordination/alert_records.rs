//! The alerts queued for agents in coordination's transactions, in the
//! fixture's store.
use anyhow::Result;
use shoal_daemon_base::notifications::Recorded as Queued;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::alerts::NewAlert;
use crate::stand_in::Recorded;

impl shoal_coordination::daemon::AlertRecords for Recorded {
    fn queue_alert_in(&self, tx: &Write<'_>, id: &SpaceId, alert: &NewAlert) -> Result<Queued> {
        let id = shoal_daemon_base::alerts::insert(tx, Some(id), alert, true, false)?;
        Ok(Queued { id, new: true })
    }
}
