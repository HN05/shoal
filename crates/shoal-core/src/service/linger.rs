//! Whether systemd keeps a user's services running once the user's last
//! session ends.
use super::{Platform, control::query};
use crate::tools::Tool;

/// Whether systemd keeps this user's services, the daemon among them,
/// running after the user's last session ends. None on macOS, and where
/// `loginctl` is missing or fails, as in a container without logind.
pub async fn lingers() -> Option<bool> {
    let Platform::Linux = Platform::current().ok()? else {
        return None;
    };
    // SAFETY: geteuid has no arguments or memory-safety preconditions.
    let user = unsafe { libc::geteuid() }.to_string();
    let shown = query(Tool::Loginctl, &["show-user", &user, "-p", "Linger"]).await;
    linger(&shown.ok()?)
}

/// The `Linger` property `loginctl show-user` printed.
fn linger(shown: &str) -> Option<bool> {
    match shown.trim().strip_prefix("Linger=")? {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
