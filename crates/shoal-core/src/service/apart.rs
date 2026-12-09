//! Starting a process apart from the systemd service this process runs as,
//! so that systemd's stop of that service, as once the daemon exited with a
//! failure, leaves it running: systemd ends every process in a service's
//! control group, and a transient scope of its own, in the service's slice,
//! keeps the process out of it. launchd ends only the process group of a
//! job whose program exited, which a process in a session of its own has
//! already left.
use std::{ffi::OsString, sync::OnceLock};

static LAUNCHER: OnceLock<Vec<OsString>> = OnceLock::new();

pub async fn start_apart_from_service(env: &crate::env::Environment) {
    remember(launcher(env).await);
}

pub(crate) fn remember(launcher: Vec<OsString>) {
    let _ = LAUNCHER.set(launcher);
}

pub(crate) fn current() -> &'static [OsString] {
    LAUNCHER.get().map_or(&[], Vec::as_slice)
}

/// The daemon's weight is given explicitly, since a scope in its slice does
/// not inherit it from the service.
async fn launcher(env: &crate::env::Environment) -> Vec<OsString> {
    let Some(service) = std::fs::read_to_string("/proc/self/cgroup")
        .ok()
        .as_deref()
        .and_then(Service::of)
    else {
        return Vec::new();
    };
    let weight = crate::process::tier::weight(shoal_protocol::executions::Tier::Daemon);
    let found = super::scope::launcher((service.slice.as_deref(), Some(weight)), env).await;
    found.unwrap_or_default()
}

#[derive(Debug, PartialEq, Eq)]
struct Service {
    slice: Option<String>,
}

impl Service {
    /// Reads `/proc/<pid>/cgroup` on the unified hierarchy.
    fn of(cgroup: &str) -> Option<Self> {
        let path = cgroup.lines().find_map(|line| line.strip_prefix("0::"))?;
        if !path.split('/').any(|unit| unit.starts_with("user@")) {
            return None;
        }
        let mut units = path.rsplit('/');
        units.next().filter(|unit| unit.ends_with(".service"))?;
        let slice = units.next().filter(|unit| unit.ends_with(".slice"));
        Some(Self {
            slice: slice.map(str::to_owned),
        })
    }
}

#[cfg(test)]
mod tests;
