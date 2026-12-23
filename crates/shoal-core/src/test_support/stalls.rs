//! Hang guards that leave out the time the machine stalls. A stalled disk
//! has held renames for minutes, delaying every process alike, so a guard
//! that counted that time would fail healthy code.
use std::{
    fs,
    future::Future,
    path::PathBuf,
    sync::{Mutex, OnceLock, PoisonError},
    thread,
    time::{Duration, Instant},
};

const PROBE_INTERVAL: Duration = Duration::from_millis(250);

/// How late a probe may finish before its lateness counts as a stall, so that
/// ordinary scheduling delays on a busy runner never extend a guard.
const PROBE_TOLERANCE: Duration = Duration::from_secs(1);

static PROBES: OnceLock<Mutex<Probes>> = OnceLock::new();

/// A limit on the time a wait may take while the machine keeps up.
pub struct HangGuard {
    limit: Duration,
    /// On Tokio's clock, so a test that pauses it runs the guard out as it
    /// would run out a timeout. Outside a runtime it is the system's clock.
    started: tokio::time::Instant,
    stalled_before: Duration,
}

impl HangGuard {
    pub fn start(limit: Duration) -> Self {
        Self {
            limit,
            started: tokio::time::Instant::now(),
            stalled_before: stalled_by(Instant::now()),
        }
    }

    pub fn remaining(&self) -> Duration {
        let stalled = stalled_by(Instant::now()).saturating_sub(self.stalled_before);
        remaining(self.limit, self.started.elapsed(), stalled)
    }

    pub fn expired(&self) -> bool {
        self.remaining().is_zero()
    }
}

/// `future`'s output, or `None` once `limit` of responsive time has passed.
pub async fn within<F: Future>(limit: Duration, future: F) -> Option<F::Output> {
    let guard = HangGuard::start(limit);
    let mut future = std::pin::pin!(future);
    loop {
        let remaining = guard.remaining();
        if remaining.is_zero() {
            return None;
        }
        if let Ok(output) = tokio::time::timeout(remaining, &mut future).await {
            return Some(output);
        }
    }
}

fn remaining(limit: Duration, elapsed: Duration, stalled: Duration) -> Duration {
    limit.saturating_sub(elapsed.saturating_sub(stalled))
}

fn stalled_by(now: Instant) -> Duration {
    probes()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .stalled_by(now)
}

fn probes() -> &'static Mutex<Probes> {
    PROBES.get_or_init(|| {
        thread::spawn(probe_continually);
        Mutex::new(Probes::new(Instant::now()))
    })
}

/// Probes the temporary directory, where tests keep their state.
fn probe_continually() {
    let written = probe_path("written");
    let renamed = probe_path("renamed");
    loop {
        thread::sleep(PROBE_INTERVAL);
        let _ = fs::write(&written, b"");
        let _ = fs::rename(&written, &renamed);
        let _ = fs::remove_file(&renamed);
        probes()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .finish_round(Instant::now());
    }
}

fn probe_path(stage: &str) -> PathBuf {
    std::env::temp_dir().join(format!(".shoal-stall-probe-{}-{stage}", std::process::id()))
}

struct Probes {
    stalled: Duration,
    round_started: Instant,
}

impl Probes {
    fn new(now: Instant) -> Self {
        Self {
            stalled: Duration::ZERO,
            round_started: now,
        }
    }

    fn finish_round(&mut self, now: Instant) {
        self.stalled += lateness(now - self.round_started);
        self.round_started = now;
    }

    /// Counts the round still running, so a guard checked during a stall
    /// already leaves it out.
    fn stalled_by(&self, now: Instant) -> Duration {
        self.stalled + lateness(now.saturating_duration_since(self.round_started))
    }
}

fn lateness(round: Duration) -> Duration {
    round.saturating_sub(PROBE_INTERVAL + PROBE_TOLERANCE)
}

#[cfg(test)]
mod tests;
