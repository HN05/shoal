use anyhow::{Context, Result};
use zbus::proxy::CacheProperties;

use super::{Lid, Platform};
use crate::logind::LoginProxy;
use shoal_daemon_base::log;

#[zbus::proxy(
    interface = "org.freedesktop.login1.User",
    default_service = "org.freedesktop.login1"
)]
pub(super) trait User {
    #[zbus(property)]
    fn idle_hint(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn sessions(&self) -> zbus::Result<Vec<(String, zbus::OwnedObjectPath)>>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
pub(super) trait Session {
    #[zbus(property)]
    fn class(&self) -> zbus::Result<String>;
}

const INPUT_DEVICES: &str = "/proc/bus/input/devices";

pub struct Logind {
    connection: zbus::Connection,
    manager: LoginProxy<'static>,
    user: UserProxy<'static>,
    lid: bool,
}

pub async fn connect() -> Option<Logind> {
    match Logind::connect().await {
        Ok(logind) => Some(logind),
        Err(error) => {
            log!("walked away: logind unavailable: {error:#}");
            None
        }
    }
}

impl Logind {
    /// Its properties are read afresh each time, since logind does not
    /// announce every change of them.
    async fn connect() -> Result<Self> {
        let connection = zbus::Connection::system()
            .await
            .context("connect to the system bus")?;
        let manager = (LoginProxy::builder(&connection))
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let lid = has_lid(&std::fs::read_to_string(INPUT_DEVICES).unwrap_or_default());
        let uid = rustix::process::getuid().as_raw();
        let path = manager.get_user(uid).await.context("find the user")?;
        let user = (UserProxy::builder(&connection))
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        Ok(Self {
            connection,
            manager,
            user,
            lid,
        })
    }
}

impl Platform for Logind {
    async fn lid(&mut self) -> Result<Option<Lid>> {
        if !self.lid {
            return Ok(None);
        }
        Ok(Some(Lid {
            closed: self.manager.lid_closed().await?,
            docked: self.manager.docked().await?,
        }))
    }

    // The user's idle hint, not the manager's, which keep-awake's idle
    // inhibitor keeps from idling. A user without a session that takes
    // input, as on a headless machine, reads as idle to logind but gives no
    // input to wait for, so counts as present.
    async fn idle(&mut self) -> Result<bool> {
        if !self.takes_input().await? {
            return Ok(false);
        }
        Ok(self.user.idle_hint().await?)
    }
}

impl Logind {
    async fn takes_input(&self) -> Result<bool> {
        for (_, path) in self.user.sessions().await? {
            let session = (SessionProxy::builder(&self.connection))
                .path(path)
                .cache_properties(CacheProperties::No)
                .build()
                .await?;
            if can_idle(&session.class().await?) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Whether a session of logind's `class` can idle, as one the user works
/// in does; a service manager's or a background session cannot.
fn can_idle(class: &str) -> bool {
    matches!(
        class,
        "user" | "user-early" | "user-incomplete" | "greeter" | "lock-screen"
    )
}

const SW_LID: u64 = 1 << 0;

fn has_lid(devices: &str) -> bool {
    (devices.lines())
        .filter_map(|line| line.strip_prefix("B: SW="))
        .filter_map(|bitmap| bitmap.split_whitespace().last())
        .filter_map(|word| u64::from_str_radix(word, 16).ok())
        .any(|switches| switches & SW_LID != 0)
}

#[cfg(test)]
mod tests;
