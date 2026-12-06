//! macOS's view of the user's presence, as IOKit holds it.
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use super::{Lid, Platform, iokit, readings};

pub struct Mac {
    timer: Option<readings::TimerReading>,
}

/// macOS's view, which is always there.
pub async fn connect() -> Option<Mac> {
    Some(Mac { timer: None })
}

impl Mac {
    /// The idle sleep timer, read again once its last reading is stale.
    fn sleep_timer(&mut self) -> Result<Option<Duration>> {
        let now = Instant::now();
        if let Some(reading) = self.timer
            && reading.fresh_at(now)
        {
            return Ok(reading.timer);
        }
        let timer = readings::sleep_timer(iokit::sleep_timer_minutes()?);
        self.timer = Some(readings::TimerReading {
            timer,
            read_at: now,
        });
        Ok(timer)
    }
}

impl Platform for Mac {
    async fn lid(&mut self) -> Result<Option<Lid>> {
        let (state, causes_sleep) = iokit::clamshell()?;
        Ok(readings::lid(state, causes_sleep))
    }

    async fn idle(&mut self) -> Result<bool> {
        let Some(timer) = self.sleep_timer()? else {
            return Ok(false);
        };
        let idle = readings::idle_time(iokit::hid_idle_time()?)
            .context("IOHIDSystem's HIDIdleTime is negative")?;
        Ok(idle >= timer)
    }
}
