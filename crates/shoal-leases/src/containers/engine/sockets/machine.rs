//! The API socket of Podman's default machine, in which Podman on macOS
//! runs its containers.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use super::read;
use crate::env::Environment;

/// The machine `podman machine init` creates when given no name.
const PODMAN_MACHINE: &str = "podman-machine-default";

/// The socket of the default machine's API, where Podman 5 serves it,
/// while the CLI's default connection is that machine.
pub(super) async fn sockets(environment: &Environment) -> Vec<PathBuf> {
    let connections = match config_dir(environment) {
        Some(dir) => read(dir.join("containers/podman-connections.json")).await,
        None => None,
    };
    let tmp = environment.var_os("TMPDIR").filter(|dir| !dir.is_empty());
    match (connections, tmp) {
        (Some(connections), Some(tmp)) if uses_default_machine(&connections) => {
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

/// Whether `connections`, the text of `podman-connections.json`, names the
/// default machine's rootless or rootful connection as the default, as
/// Podman marks it, so one of that name to another host does not count.
/// Any other default, or none, which leaves `containers.conf` to name one,
/// names a host only the CLI knows.
fn uses_default_machine(connections: &str) -> bool {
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
    let Ok(File { connection }) = serde_json::from_str::<File>(connections) else {
        return false;
    };
    let default = &connection.default;
    let named = default == PODMAN_MACHINE || default.strip_suffix("-root") == Some(PODMAN_MACHINE);
    named && (connection.connections.get(default)).is_some_and(|default| default.is_machine)
}

#[cfg(test)]
mod tests;
