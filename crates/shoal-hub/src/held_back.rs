//! How long the hub holds back a number nothing refers to any longer, a
//! member's or an alert's, before it gives the number again.
use std::time::Duration;

use crate::time::UnixTime;

/// The quiet period of a freed number, which no config tunes.
pub(crate) const HELD_BACK: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The start of the quiet periods that have not ended by `now`: a number
/// freed at this time or later is still held back.
pub(crate) fn quiet_since(now: UnixTime) -> UnixTime {
    now - HELD_BACK
}
