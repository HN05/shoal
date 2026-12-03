//! A machine where no agent starts or ends.
use crate::daemon::Signals;

/// No agent here starts or ends.
pub(super) struct Quiet;

impl Signals for Quiet {
    fn watch_agents(&self) -> tokio::sync::watch::Receiver<u64> {
        tokio::sync::watch::channel(0).1
    }
}

/// Agents start or end here whenever the test's sender says so.
pub(super) struct Watched(pub tokio::sync::watch::Receiver<u64>);

impl Signals for Watched {
    fn watch_agents(&self) -> tokio::sync::watch::Receiver<u64> {
        self.0.clone()
    }
}
