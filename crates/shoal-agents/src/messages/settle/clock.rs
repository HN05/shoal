//! A test can stop it and move it by hand, so no test depends on when the next
//! second begins.
use std::time::Duration;

use crate::time::UnixTime;

#[derive(Default)]
pub struct SettleClock {
    #[cfg(any(test, feature = "test-support"))]
    stopped: std::sync::Mutex<Option<Stopped>>,
    #[cfg(any(test, feature = "test-support"))]
    sleeping: tokio::sync::Notify,
}

impl SettleClock {
    pub(crate) fn now(&self) -> UnixTime {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(stopped) = &*self.stopped.lock().unwrap() {
            return stopped.now;
        }
        UnixTime::now()
    }

    pub(crate) async fn sleep(&self, duration: Duration) {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(woken) = self.stopped_sleep(duration) {
            let _ = woken.await;
            return;
        }
        tokio::time::sleep(duration).await;
    }

    pub async fn wait_out(&self, hold: Option<Duration>) {
        match hold {
            Some(hold) => self.sleep(hold).await,
            None => std::future::pending().await,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
struct Stopped {
    now: UnixTime,
    sleepers: Vec<Sleeper>,
}

#[cfg(any(test, feature = "test-support"))]
struct Sleeper {
    end: UnixTime,
    wake: tokio::sync::oneshot::Sender<()>,
}

#[cfg(any(test, feature = "test-support"))]
impl SettleClock {
    pub fn stop(&self) {
        let now = self.now();
        *self.stopped.lock().unwrap() = Some(Stopped {
            now,
            sleepers: Vec::new(),
        });
    }

    /// Waits until something sleeps, then wakes every sleep that ends by the
    /// end of the earliest.
    pub async fn advance(&self) {
        loop {
            let sleeping = self.sleeping.notified();
            {
                let mut stopped = self.stopped.lock().unwrap();
                let stopped = stopped.as_mut().expect("the clock is stopped");
                stopped.sleepers.retain(|sleeper| !sleeper.wake.is_closed());
                if let Some(end) = stopped.sleepers.iter().map(|sleeper| sleeper.end).min() {
                    stopped.now = stopped.now.max(end);
                    let now = stopped.now;
                    let (done, waiting) = std::mem::take(&mut stopped.sleepers)
                        .into_iter()
                        .partition::<Vec<_>, _>(|sleeper| sleeper.end <= now);
                    stopped.sleepers = waiting;
                    for sleeper in done {
                        let _ = sleeper.wake.send(());
                    }
                    return;
                }
            }
            sleeping.await;
        }
    }

    fn stopped_sleep(&self, duration: Duration) -> Option<tokio::sync::oneshot::Receiver<()>> {
        let (wake, woken) = tokio::sync::oneshot::channel();
        {
            let mut stopped = self.stopped.lock().unwrap();
            let stopped = stopped.as_mut()?;
            let end = stopped.now + duration;
            stopped.sleepers.push(Sleeper { end, wake });
        }
        self.sleeping.notify_waiters();
        Some(woken)
    }
}
