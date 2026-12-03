//! The Unix sockets on which a container runtime may serve its API to this
//! machine, found as its CLI finds the host it talks to.
use std::path::{Path, PathBuf};

use crate::env::Environment;
use shoal_protocol::containers::ContainerRuntime;

/// The socket the Docker CLI talks to when nothing names another.
const DOCKER_SOCKET: &str = "/var/run/docker.sock";

/// The sockets of `runtime`, in the order to try them, given the daemon's
/// `environment`. None where the CLI talks to a host only it reaches, such
/// as one over SSH or TCP.
pub(super) async fn candidates(
    runtime: ContainerRuntime,
    environment: &Environment,
) -> Vec<PathBuf> {
    match runtime {
        ContainerRuntime::Docker => docker(environment).into_iter().collect(),
        ContainerRuntime::Podman => podman(environment),
    }
}

/// The socket of the host the Docker CLI talks to: `DOCKER_HOST`, else the
/// default socket.
fn docker(environment: &Environment) -> Option<PathBuf> {
    match environment.nonempty("DOCKER_HOST") {
        Some(host) => unix_socket(host),
        None => Some(PathBuf::from(DOCKER_SOCKET)),
    }
}

/// The sockets Podman's API may be on: `CONTAINER_HOST`, else its service's
/// for this user. None where `CONTAINER_CONNECTION` names a connection,
/// which only the CLI reads.
fn podman(environment: &Environment) -> Vec<PathBuf> {
    if let Some(host) = environment.nonempty("CONTAINER_HOST") {
        return unix_socket(host).into_iter().collect();
    }
    if environment.is_nonempty("CONTAINER_CONNECTION") {
        return Vec::new();
    }
    podman_defaults(environment)
}

fn podman_defaults(environment: &Environment) -> Vec<PathBuf> {
    let runtime_dir = environment.var_os("XDG_RUNTIME_DIR");
    (runtime_dir.filter(|dir| !dir.is_empty()))
        .map(|dir| Path::new(dir).join("podman/podman.sock"))
        .into_iter()
        .collect()
}

/// The socket a host URL names, where it is `unix://<path>`.
fn unix_socket(url: &str) -> Option<PathBuf> {
    let path = url.strip_prefix("unix://")?;
    (!path.is_empty()).then(|| PathBuf::from(path))
}

#[cfg(test)]
mod tests;
