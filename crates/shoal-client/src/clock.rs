//! Time as a native process keeps it: Tokio's clock, which tests pause.
use shoal_protocol::time::UnixTime;

pub(crate) use tokio::time::{Instant, sleep, timeout, timeout_at};

/// The wall-clock time.
pub(crate) fn now() -> UnixTime {
    UnixTime::now()
}
