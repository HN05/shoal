//! The API socket of Podman's default machine, in which Podman on macOS
//! runs its containers.
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::read;
use crate::env::Environment;

/// The machine `podman machine init` creates when given no name.
const PODMAN_MACHINE: &str = "podman-machine-default";

/// The sockets of the default machine's API, while the connection the CLI
/// uses by default is that machine's: Podman 5's under the temporary
/// directory, then Podman 4's under its data directory.
pub(super) async fn sockets(environment: &Environment) -> Vec<PathBuf> {
    let connections = match config_dir(environment) {
        Some(dir) => read(dir.join("containers/podman-connections.json")).await,
        None => None,
    };
    if !uses_default_machine(connections.as_deref()) {
        return Vec::new();
    }
    let mut sockets = Vec::new();
    if let Some(tmp) = environment.var_os("TMPDIR").filter(|dir| !dir.is_empty()) {
        let name = format!("{PODMAN_MACHINE}-api.sock");
        sockets.push(Path::new(tmp).join("podman").join(name));
    }
    if let Ok(home) = environment.home() {
        let machines = home.join(".local/share/containers/podman/machine");
        sockets.push(machines.join(PODMAN_MACHINE).join("podman.sock"));
        sockets.push(machines.join("qemu/podman.sock"));
    }
    sockets
}

/// Podman's config directory: `XDG_CONFIG_HOME`, else `~/.config`.
fn config_dir(environment: &Environment) -> Option<PathBuf> {
    match environment
        .var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
    {
        Some(dir) => Some(dir.into()),
        None => Some(environment.home().ok()?.join(".config")),
    }
}

/// Whether `connections`, the text of `podman-connections.json`, leaves
/// the CLI on the default machine: it names no default, or the machine's
/// rootless or rootful connection.
fn uses_default_machine(connections: Option<&str>) -> bool {
    #[derive(Deserialize)]
    struct Connections {
        #[serde(rename = "Connection", default)]
        connection: Defaults,
    }
    #[derive(Default, Deserialize)]
    struct Defaults {
        #[serde(rename = "Default", default)]
        default: String,
    }
    let Some(connections) = connections else {
        return true;
    };
    let Ok(connections) = serde_json::from_str::<Connections>(connections) else {
        return false;
    };
    let default = connections.connection.default;
    default.is_empty()
        || default == PODMAN_MACHINE
        || default.strip_suffix("-root") == Some(PODMAN_MACHINE)
}

#[cfg(test)]
mod tests;
