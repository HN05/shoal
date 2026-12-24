use std::time::Duration;

use shoal_core::host_readings::HostReadings;

#[cfg(target_os = "macos")]
mod iokit;
#[cfg(target_os = "linux")]
mod logind;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod unsupported;

#[cfg(target_os = "macos")]
use iokit::{self as platform, IoKit as Native};
#[cfg(target_os = "linux")]
use logind::{self as platform, Logind as Native};
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use unsupported::{self as platform, Unsupported as Native};

pub enum PowerEvent<H> {
    /// The machine goes to sleep once `hold` drops, or once `allowance`
    /// passes, without a hold where the platform gave none.
    Sleeping {
        hold: Option<H>,
        allowance: Duration,
    },
    Woke,
}

#[expect(
    async_fn_in_trait,
    reason = "the daemon awaits it in the task that reads the platform"
)]
pub trait PowerEvents {
    type Hold;

    async fn next(&mut self) -> Option<PowerEvent<Self::Hold>>;
}

/// None on a fixed host, which never sleeps.
pub async fn connect(host: &HostReadings) -> Option<Native> {
    match host.follows_machine() {
        true => platform::connect().await,
        false => None,
    }
}
