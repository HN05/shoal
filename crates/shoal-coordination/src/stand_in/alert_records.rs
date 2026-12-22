use anyhow::Result;
use shoal_daemon_base::alerts::Refused;
use shoal_daemon_base::notifications::Recorded as Queued;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use super::Recorded;
use crate::{alerts::NewAlert, daemon::AlertRecords};

impl AlertRecords for Recorded {
    fn queue_alert_in(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        alert: &NewAlert,
        for_user: bool,
    ) -> Result<Result<Queued, Refused>> {
        if !shoal_store::spaces::exists(&tx.state(), id) {
            return Ok(Err(Refused::Absent(id.clone())));
        }
        let id = shoal_daemon_base::alerts::insert(tx, Some(id), alert, for_user)?;
        Ok(Ok(Queued { id, new: true }))
    }
}
