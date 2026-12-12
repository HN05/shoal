//! Time as a native process keeps it: Tokio's clock, which tests pause.
pub(crate) use tokio::time::{Instant, sleep, timeout, timeout_at};
