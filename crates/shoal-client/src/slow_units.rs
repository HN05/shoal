//! Reading the daemon's slow record: its units of work that took longer
//! than its threshold, with where their time went.
use anyhow::Result;
use shoal_protocol::{protocol::DaemonMethod, slow_units::SlowUnit, time::UnixTime};

use crate::connection::{Daemon, request};

/// The slow units that ended at or after `since`, the newest first, as far
/// as the caller's scope reaches.
pub async fn slow_units(daemon: &impl Daemon, since: Option<UnixTime>) -> Result<Vec<SlowUnit>> {
    request(daemon, DaemonMethod::SlowUnits { since }).await
}
