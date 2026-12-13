//! Podman on macOS runs its containers in its default machine.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use super::read;
use crate::env::Environment;

/// The machine `podman machine init` creates when given no name.
const PODMAN_MACHINE: &str = "podman-machine-default";

/// The directories Podman 5 keeps a machine's config in, one per provider.
const PROVIDERS: [&str; 3] = ["applehv", "libkrun", "qemu"];

/// Podman 5 serves this socket. It counts only while the CLI's default
/// connection reaches the account the socket serves.
pub(super) async fn sockets(environment: &Environment) -> Vec<PathBuf> {
    let tmp = environment.var_os("TMPDIR").filter(|dir| !dir.is_empty());
    let (Some(config), Some(tmp)) = (config_dir(environment), tmp) else {
        return Vec::new();
    };
    let connections = read(config.join("containers/podman-connections.json")).await;
    let mut machines = Vec::new();
    for provider in PROVIDERS {
        let file = format!("containers/podman/machine/{provider}/{PODMAN_MACHINE}.json");
        machines.extend(read(config.join(file)).await);
    }
    match (connections, machines.as_slice()) {
        (Some(connections), [machine]) if serves_default(&connections, machine) => {
            let name = format!("{PODMAN_MACHINE}-api.sock");
            vec![Path::new(tmp).join("podman").join(name)]
        }
        _ => Vec::new(),
    }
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

/// The socket serves the account the machine runs as, which its config
/// `machine` says, so the default connection in `podman-connections.json`
/// must be the machine's connection to that account, as Podman marks it:
/// rootful or rootless. Any other default, or none, which leaves
/// `containers.conf` to name one, names a host only the CLI knows.
fn serves_default(connections: &str, machine: &str) -> bool {
    let (Some(default), Some(rootful)) = (machine_default(connections), rootful(machine)) else {
        return false;
    };
    match rootful {
        true => default.strip_suffix("-root") == Some(PODMAN_MACHINE),
        false => default == PODMAN_MACHINE,
    }
}

fn machine_default(connections: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct File {
        #[serde(rename = "Connection")]
        connection: Connections,
    }
    #[derive(Deserialize)]
    struct Connections {
        #[serde(rename = "Default")]
        default: String,
        #[serde(rename = "Connections", default)]
        connections: HashMap<String, Connection>,
    }
    #[derive(Deserialize)]
    struct Connection {
        #[serde(rename = "IsMachine", default)]
        is_machine: bool,
    }
    let File { connection } = serde_json::from_str(connections).ok()?;
    let machine =
        (connection.connections.get(&connection.default)).is_some_and(|default| default.is_machine);
    machine.then_some(connection.default)
}

fn rootful(machine: &str) -> Option<bool> {
    #[derive(Deserialize)]
    struct Machine {
        #[serde(rename = "HostUser")]
        host_user: HostUser,
    }
    #[derive(Deserialize)]
    struct HostUser {
        #[serde(rename = "Rootful")]
        rootful: bool,
    }
    let machine: Machine = serde_json::from_str(machine).ok()?;
    Some(machine.host_user.rootful)
}

#[cfg(test)]
mod tests;
