use std::time::Duration;

use crate::time::UnixTime;

pub(crate) const HELD_BACK: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub(crate) fn quiet_since(now: UnixTime) -> UnixTime {
    now - HELD_BACK
}
