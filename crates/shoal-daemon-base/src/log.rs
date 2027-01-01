use std::time::Duration;

use tokio::time::Instant;

use crate::slow_record;

#[cfg(any(test, feature = "test-support"))]
pub use subscriber::install_for_test;
pub use subscriber::{Levels, install};
// For `log!`, whose expansion names it in every crate that logs.
#[doc(hidden)]
pub use tracing;

mod line;
mod subscriber;

const REPORTED_AFTER: Duration = Duration::from_secs(60);

/// The subscriber drops a line it cannot write: a full disk must not end the
/// task that logs, as `eprintln!` would.
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => {
        $crate::log::tracing::info!($($arg)*)
    };
}

pub async fn when_slow<T>(what: &str, work: impl Future<Output = T>) -> T {
    let started = Instant::now();
    let mut work = std::pin::pin!(work);
    tokio::select! {
        output = &mut work => return output,
        () = tokio::time::sleep(REPORTED_AFTER) => {
            let waits = (slow_record::current_wait())
                .map(|wait| format!(", waiting for {wait}"))
                .unwrap_or_default();
            log!("{what} still running after {}{waits}", elapsed(REPORTED_AFTER));
        }
    }
    let output = work.await;
    log!("{what} finished after {}", elapsed(started.elapsed()));
    output
}

pub fn elapsed(duration: Duration) -> String {
    let seconds = duration.as_secs();
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, seconds) => format!("{seconds}s"),
        (0, minutes, seconds) => format!("{minutes}m {seconds}s"),
        (hours, minutes, _) => format!("{hours}h {minutes}m"),
    }
}

#[cfg(feature = "test-support")]
pub fn capture(file: std::fs::File) -> tracing::subscriber::DefaultGuard {
    let (subscriber, _) =
        subscriber::subscriber(Default::default(), move || file.try_clone().unwrap());
    tracing::subscriber::set_default(subscriber)
}

#[cfg(test)]
mod tests;
