//! Hang guards that leave out the time the machine stalls. A stalled disk
//! has held renames for minutes, delaying every process alike, so a guard
//! that counted that time would fail healthy code.
use std::{
    fmt, fs,
    future::{Future, IntoFuture},
    path::PathBuf,
    sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

/// How long a test's wait may take while the machine keeps up. A wait this
/// long has hung.
pub const HANG_LIMIT: Duration = Duration::from_secs(60);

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

/// `future`'s output. Once [`HANG_LIMIT`] of responsive time has passed, it
/// panics, naming `awaited` and the caller, so a hung test says what it
/// waited for.
#[track_caller]
pub fn guard<F: IntoFuture>(
    awaited: impl fmt::Display,
    future: F,
) -> impl Future<Output = F::Output> {
    guard_within(HANG_LIMIT, awaited, future)
}

/// [`guard`] with another limit, for a wait on work that runs guarded waits
/// of its own, such as a test in a child process.
#[track_caller]
pub fn guard_within<F: IntoFuture>(
    limit: Duration,
    awaited: impl fmt::Display,
    future: F,
) -> impl Future<Output = F::Output> {
    let caller = std::panic::Location::caller();
    async move {
        within(limit, future).await.unwrap_or_else(|| {
            panic!("waited {limit:?} for {awaited} while the machine kept up, at {caller}")
        })
    }
}

/// The next value `receiver` gives. Once [`HANG_LIMIT`] of responsive time
/// has passed, or the sender is gone, it panics, naming `awaited` and the
/// caller.
#[track_caller]
pub fn receive<T>(awaited: impl fmt::Display, receiver: &mpsc::Receiver<T>) -> T {
    receive_within(HANG_LIMIT, awaited, receiver)
}

/// [`receive`] with another limit, for a value that comes only after work
/// that runs guarded waits of its own.
#[track_caller]
pub fn receive_within<T>(
    limit: Duration,
    awaited: impl fmt::Display,
    receiver: &mpsc::Receiver<T>,
) -> T {
    let caller = std::panic::Location::caller();
    let guard = BlockingGuard::start(limit);
    loop {
        let remaining = guard.remaining();
        if remaining.is_zero() {
            panic!("waited {limit:?} for {awaited} while the machine kept up, at {caller}")
        }
        match receiver.recv_timeout(remaining) {
            Ok(value) => return value,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("{awaited} never came: its sender is gone, at {caller}")
            }
        }
    }
}

/// `held` once `condition` no longer holds of it, as `condvar` wakes this
/// thread. Once [`HANG_LIMIT`] of responsive time has passed, it panics,
/// naming `awaited` and the caller.
#[track_caller]
pub fn wait_while<'a, T>(
    awaited: impl fmt::Display,
    condvar: &Condvar,
    mut held: MutexGuard<'a, T>,
    mut condition: impl FnMut(&mut T) -> bool,
) -> MutexGuard<'a, T> {
    let caller = std::panic::Location::caller();
    let guard = BlockingGuard::start(HANG_LIMIT);
    loop {
        let remaining = guard.remaining();
        if remaining.is_zero() {
            panic!("waited {HANG_LIMIT:?} for {awaited} while the machine kept up, at {caller}")
        }
        let (next, waited) = condvar
            .wait_timeout_while(held, remaining, &mut condition)
            .unwrap_or_else(PoisonError::into_inner);
        if !waited.timed_out() {
            return next;
        }
        held = next;
    }
}

/// A meeting point that holds each of `parts` callers until all have
/// arrived, so a test can show that work runs at once.
pub fn together(parts: usize) -> impl Fn() + Send + Sync {
    let arrivals = std::sync::Arc::new((Mutex::new(0), Condvar::new()));
    move || {
        let (count, arrived) = &*arrivals;
        let mut count = count.lock().unwrap_or_else(PoisonError::into_inner);
        *count += 1;
        arrived.notify_all();
        drop(wait_while(
            format!("{parts} callers"),
            arrived,
            count,
            |count| *count < parts,
        ));
    }
}

/// A [`HangGuard`] on the system's clock, for a wait that blocks the thread
/// a paused Tokio clock would need to move.
struct BlockingGuard {
    limit: Duration,
    started: Instant,
    stalled_before: Duration,
}

impl BlockingGuard {
    fn start(limit: Duration) -> Self {
        let started = Instant::now();
        Self {
            limit,
            started,
            stalled_before: stalled_by(started),
        }
    }

    fn remaining(&self) -> Duration {
        let now = Instant::now();
        let stalled = stalled_by(now).saturating_sub(self.stalled_before);
        remaining(self.limit, now - self.started, stalled)
    }
}

/// `future`'s output, or `None` once `limit` of responsive time has passed.
pub async fn within<F: IntoFuture>(limit: Duration, future: F) -> Option<F::Output> {
    let guard = HangGuard::start(limit);
    let mut future = std::pin::pin!(future.into_future());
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
