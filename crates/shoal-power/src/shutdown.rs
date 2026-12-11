use std::time::Duration;

use anyhow::Result;

#[cfg(target_os = "linux")]
mod logind;
#[cfg(not(target_os = "linux"))]
mod unsupported;

#[cfg(target_os = "linux")]
pub use logind::connect;
#[cfg(not(target_os = "linux"))]
pub use unsupported::connect;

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
