//! Timing the gates: how long a caller waited for one and how long it held
//! it, as steps of the unit of work its task does.
use shoal_protocol::profile::{self, Kind, Source};
use tokio::time::Instant;

/// A held gate, which counts the time it was held, once dropped, as a step
/// of the unit of work of the task that drops it.
#[must_use = "the gate is released at once when dropped"]
pub struct Held<G> {
    _guard: G,
    gate: &'static str,
    since: Instant,
}

impl<G> std::fmt::Debug for Held<G> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held").field("gate", &self.gate).finish()
    }
}

impl<G> Drop for Held<G> {
    fn drop(&mut self) {
        let gate = self.gate;
        profile::step(Kind::GateHold, self.since.elapsed(), || Source::Named(gate));
    }
}

/// Wait for the gate `gate` through `lock`, counting the wait.
pub(super) async fn wait<G>(gate: &'static str, lock: impl Future<Output = G>) -> Held<G> {
    let started = Instant::now();
    let guard = lock.await;
    profile::step(Kind::GateWait, started.elapsed(), || Source::Named(gate));
    hold(gate, guard)
}

/// The gate `gate`, held through `guard` from now.
pub(super) fn hold<G>(gate: &'static str, guard: G) -> Held<G> {
    Held {
        _guard: guard,
        gate,
        since: Instant::now(),
    }
}
