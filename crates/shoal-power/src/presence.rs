use anyhow::Result;
use shoal_core::host_readings::HostReadings;

#[cfg(target_os = "macos")]
mod iokit;
#[cfg(target_os = "linux")]
mod logind;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", test))]
mod readings;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod unsupported;

#[cfg(target_os = "linux")]
use logind::{self as platform, Logind as Native};
#[cfg(target_os = "macos")]
use macos::{self as platform, Mac as Native};
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use unsupported::{self as platform, Unsupported as Native};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lid {
    pub closed: bool,
    pub docked: bool,
}

#[expect(
    async_fn_in_trait,
    reason = "the daemon awaits it in the task that reads the platform"
)]
pub trait Platform {
    async fn lid(&mut self) -> Result<Option<Lid>>;

    async fn idle(&mut self) -> Result<bool>;
}

/// None on a fixed host, whose user stays.
pub async fn connect(host: &HostReadings) -> Option<Native> {
    match host.follows_machine() {
        true => platform::connect().await,
        false => None,
    }
}

pub async fn away(platform: &mut impl Platform) -> Result<bool> {
    match platform.lid().await? {
        Some(Lid { closed: false, .. }) => Ok(false),
        Some(Lid { docked: false, .. }) => Ok(true),
        Some(Lid { docked: true, .. }) | None => platform.idle().await,
    }
}

#[cfg(test)]
mod tests;
