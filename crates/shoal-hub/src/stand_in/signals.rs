//! A machine where no agent starts or ends.
use crate::daemon::Signals;

/// No agent here starts or ends. It keeps its sender, since a closed
/// channel ends the waits on it rather than keeping them waiting.
pub(super) struct Quiet(tokio::sync::watch::Sender<u64>);

impl Default for Quiet {
    fn default() -> Self {
        Self(tokio::sync::watch::Sender::new(0))
    }
}

impl Signals for Quiet {
    fn watch_agents(&self) -> tokio::sync::watch::Receiver<u64> {
        self.0.subscribe()
    }
}

/// Agents start or end here whenever the test's sender says so.
pub(super) struct Watched(pub tokio::sync::watch::Receiver<u64>);

impl Signals for Watched {
    fn watch_agents(&self) -> tokio::sync::watch::Receiver<u64> {
        self.0.clone()
    }
}
