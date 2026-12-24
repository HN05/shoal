use std::time::Duration;

use anyhow::Result;
use shoal_core::host_readings::HostReadings;

#[cfg(target_os = "linux")]
mod logind;
#[cfg(not(target_os = "linux"))]
mod unsupported;

#[cfg(target_os = "linux")]
use logind::{self as platform, Logind as Native};
#[cfg(not(target_os = "linux"))]
use unsupported::{self as platform, Unsupported as Native};

#[expect(
    async_fn_in_trait,
    reason = "the daemon awaits it in the task that holds the lock"
)]
pub trait LoginManager {
    /// Holds the shutdown off until dropped, or until the login manager's
    /// delay limit passes.
    type Lock;

    async fn delay_shutdown(&self) -> Result<Self::Lock>;

    async fn delay_limit(&self) -> Duration;

    async fn announcement(&mut self) -> Option<bool>;
}

/// None on a fixed host, which never shuts down.
pub async fn connect(host: &HostReadings) -> Option<Native> {
    match host.follows_machine() {
        true => platform::connect().await,
        false => None,
    }
}
