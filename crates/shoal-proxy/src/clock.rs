use std::{future::Future, pin::Pin, time::Duration};

use shoal_time::UnixTime;

#[cfg(test)]
mod manual;
#[cfg(test)]
pub(crate) use manual::{MANUAL_UNIX_START, Manual};

pub(crate) type Sleep = Pin<Box<dyn Future<Output = ()> + Send>>;

pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> Duration;

    fn unix_time(&self) -> UnixTime;

    fn sleep(&self, duration: Duration) -> Sleep;

    fn deadline(&self, duration: Duration) -> Sleep {
        self.sleep(duration)
    }
}

pub(crate) struct Tokio(tokio::time::Instant);

impl Tokio {
    pub(crate) fn new() -> Self {
        Self(tokio::time::Instant::now())
    }
}

impl Clock for Tokio {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn unix_time(&self) -> UnixTime {
        UnixTime::now()
    }

    fn sleep(&self, duration: Duration) -> Sleep {
        Box::pin(tokio::time::sleep(duration))
    }
}
