//! macOS's view of the user's presence, as IOKit holds it.
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use shoal_daemon_base::log;

use super::{Lid, Platform, iokit::IoKit, readings};

/// How long a reading of the idle sleep timer serves: it changes only when
/// the user changes the power settings or the Mac changes power source.
const TIMER_LIFETIME: Duration = Duration::from_secs(5 * 60);

pub struct Mac {
    iokit: IoKit,
    /// The idle sleep timer, with when it was read.
    timer: Option<(Instant, Option<Duration>)>,
}

/// macOS's view, none when IOKit fails to load.
pub async fn connect() -> Option<Mac> {
    let Some(iokit) = IoKit::load() else {
        log!("walked away: IOKit or Core Foundation did not load");
        return None;
    };
    Some(Mac { iokit, timer: None })
}

impl Mac {
    /// The idle sleep timer, read again once its last reading is older than
    /// `TIMER_LIFETIME`.
    fn sleep_timer(&mut self) -> Result<Option<Duration>> {
        let now = Instant::now();
        if let Some((read_at, timer)) = self.timer
            && now.duration_since(read_at) < TIMER_LIFETIME
        {
            return Ok(timer);
        }
        let timer = readings::sleep_timer(self.iokit.sleep_timer_minutes()?);
        self.timer = Some((now, timer));
        Ok(timer)
    }
}

impl Platform for Mac {
    async fn lid(&mut self) -> Result<Option<Lid>> {
        let (state, causes_sleep) = self.iokit.clamshell()?;
        Ok(readings::lid(state, causes_sleep))
    }

    async fn idle(&mut self) -> Result<bool> {
        let Some(timer) = self.sleep_timer()? else {
            return Ok(false);
        };
        let idle = readings::idle_time(self.iokit.hid_idle_time()?)
            .context("IOHIDSystem's HIDIdleTime is negative")?;
        Ok(idle >= timer)
    }
}
