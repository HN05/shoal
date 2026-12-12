//! Time as a native process and a browser's page each keep it. A native
//! process takes Tokio's clock, which tests pause.
use shoal_protocol::time::UnixTime;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use tokio::time::{Instant, sleep, timeout, timeout_at};

#[cfg(target_arch = "wasm32")]
pub(crate) use browser::{Instant, sleep, timeout, timeout_at};

/// The wall-clock time.
pub(crate) fn now() -> UnixTime {
    #[cfg(not(target_arch = "wasm32"))]
    return UnixTime::now();
    #[cfg(target_arch = "wasm32")]
    return UnixTime::from_seconds((js_sys::Date::now() / 1000.0) as i64);
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use std::{future::Future, pin::pin, time::Duration};

    use futures_util::future::{Either, select};
    pub(crate) use web_time::Instant;

    /// A wait that outlasted its limit.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct Elapsed;

    impl std::fmt::Display for Elapsed {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("deadline has elapsed")
        }
    }

    impl std::error::Error for Elapsed {}

    pub(crate) async fn sleep(duration: Duration) {
        gloo_timers::future::sleep(duration).await;
    }

    pub(crate) async fn timeout<T>(
        duration: Duration,
        future: impl Future<Output = T>,
    ) -> Result<T, Elapsed> {
        match select(pin!(future), pin!(sleep(duration))).await {
            Either::Left((done, _)) => Ok(done),
            Either::Right(_) => Err(Elapsed),
        }
    }

    pub(crate) async fn timeout_at<T>(
        deadline: Instant,
        future: impl Future<Output = T>,
    ) -> Result<T, Elapsed> {
        timeout(deadline.saturating_duration_since(Instant::now()), future).await
    }
}
